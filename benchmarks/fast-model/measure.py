#!/usr/bin/env python3
"""Measure the fast method and conventional compressors on a frozen corpus.

`fetch` downloads the files of a manifest and checks every digest. `run` runs one
process at a time, restores every archive and compares it with its source. `table`
joins the results of several runs and prints them as Markdown. Peak memory and
times come from macOS `/usr/bin/time -l`.
"""

import argparse
import bz2
from datetime import datetime, timezone
import gzip
import hashlib
import io
import json
import lzma
import os
from pathlib import Path
import platform
import re
import subprocess
import tarfile
import tempfile
import time
from urllib.request import Request, urlopen
import zipfile

SOUL = {
    "soul-fast-1": ["--method", "fast", "--level", "1"],
    "soul-fast-2": ["--method", "fast", "--level", "2"],
    "soul-cm-4": ["--method", "cm", "--level", "4"],
}
GENERAL = ["xz-9e", "zstd-19", "zstd-22-long", "brotli-11-lw24", "bzip2-9"]
REFERENCES = ["7z-ppmd", "zpaq-m5"]


def streams(threads):
    """Commands that write to standard output. Brotli and bzip2 have no threads."""
    xz = f"--threads={threads}"
    zstd = [f"-T{threads}"] if threads > 1 else ["--single-thread"]
    return {
        "xz-9e": (["xz", "-9e", xz, "-c"], ["xz", "-dc", xz]),
        "zstd-19": (["zstd", "-q", "-19", *zstd, "-c"], ["zstd", "-q", "-dc"]),
        "zstd-22-long": (["zstd", "-q", "--ultra", "-22", "--long=27", *zstd, "-c"],
                         ["zstd", "-q", "-dc", "--long=27"]),
        "brotli-11-lw24": (["brotli", "-q", "11", "--large_window=24", "-c"],
                           ["brotli", "-dc", "--large_window=24"]),
        "bzip2-9": (["bzip2", "-9", "-c"], ["bzip2", "-dc"]),
    }


def sha256(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def now():
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def uptime():
    return subprocess.run(["uptime"], capture_output=True, text=True).stdout.strip()


def power():
    done = subprocess.run(["pmset", "-g", "batt"], capture_output=True, text=True)
    return (done.stdout.splitlines() or ["unknown"])[0]


def download(url):
    request = Request(url, headers={"User-Agent": "soul-compress-benchmark"})
    with urlopen(request, timeout=120) as response:
        return response.read()


def unpack(data, how):
    """The file inside a download: `how` is a format, and a member after a colon."""
    kind, _, member = how.partition(":")
    if kind == "none":
        return data
    if kind == "zip":
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            return archive.read(member)
    data = {"gzip": gzip, "xz": lzma, "bzip2": bz2}[kind].decompress(data)
    if member:
        with tarfile.open(fileobj=io.BytesIO(data)) as archive:
            return archive.extractfile(member).read()
    return data


def fetch(args):
    args.corpus.mkdir(parents=True, exist_ok=True)
    for entry in json.loads(args.manifest.read_text())["files"]:
        path = args.corpus / entry["file"]
        if path.exists() and sha256(path) == entry["sha256"]:
            continue
        data = download(entry["url"])
        if hashlib.sha256(data).hexdigest() != entry["download_sha256"]:
            raise SystemExit(f"the download of {entry['file']} has changed")
        data = unpack(data, entry["unpack"])
        if hashlib.sha256(data).hexdigest() != entry["sha256"]:
            raise SystemExit(f"{entry['file']} has changed")
        path.write_bytes(data)
        print(f"{entry['file']}: {len(data)} bytes", flush=True)


def timed(command, cwd, output=None):
    """Run a command and return its wall and CPU seconds and its peak resident bytes."""
    with tempfile.TemporaryFile() as errors, open(output or os.devnull, "wb") as sink:
        start = time.perf_counter()
        done = subprocess.run(["/usr/bin/time", "-l", *map(str, command)], cwd=cwd,
                              stdin=subprocess.DEVNULL, stdout=sink, stderr=errors)
        wall = time.perf_counter() - start
        errors.seek(0)
        text = errors.read().decode(errors="replace")
    if done.returncode:
        raise RuntimeError(f"{command} failed: {text[:500]}")
    clock = re.search(r"([\d.]+) real\s+([\d.]+) user\s+([\d.]+) sys", text)
    return {
        "wall_seconds": round(wall, 4),
        "cpu_seconds": round(float(clock[2]) + float(clock[3]), 2),
        "peak_rss_bytes": int(re.search(r"(\d+)\s+maximum resident set size", text)[1]),
        "load_1m": round(os.getloadavg()[0], 1),
    }


class Methods:
    def __init__(self, args):
        self.candidate = args.candidate.resolve()
        self.zpaq = args.zpaq.resolve() if args.zpaq else None
        self.threads = args.threads
        self.streams = streams(args.threads)

    def encode(self, method, source, work):
        archive = work / "archive"
        if method in SOUL:
            return archive, timed([self.candidate, "compress", source, "-o", archive, *SOUL[method],
                                   "--threads", self.threads], work)
        if method == "7z-ppmd":
            archive = work / "archive.7z"
            return archive, timed(["7z", "a", "-m0=PPMd:o=8:mem=192m", "-mmt=off", "-mtm=off",
                                   archive, source], work)
        if method == "zpaq-m5":
            archive = work / "archive.zpaq"
            return archive, timed([self.zpaq, "a", archive, source.name, "-m5",
                                   f"-t{self.threads}"], source.parent)
        return archive, timed([*self.streams[method][0], source], work, archive)

    def decode(self, method, archive, source, work):
        restored = work / "restored"
        if method in SOUL:
            return restored, timed([self.candidate, "decompress", archive, "-o", restored,
                                    "--threads", self.threads], work)
        if method == "7z-ppmd":
            return restored, timed(["7z", "x", "-so", archive], work, restored)
        if method == "zpaq-m5":
            folder = work / "extracted"
            folder.mkdir()
            return folder / source.name, timed([self.zpaq, "x", archive, f"-t{self.threads}"],
                                               folder)
        return restored, timed([*self.streams[method][1], archive], work, restored)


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
    names = args.methods or [*SOUL, *GENERAL, *REFERENCES]
    for entry in entries:
        path = args.corpus / entry["file"]
        if path.stat().st_size != entry["bytes"] or sha256(path) != entry["sha256"]:
            raise SystemExit(f"{path} does not match its manifest")
    report = {
        "version": 1,
        "corpus": manifest["corpus"],
        "manifest_sha256": sha256(args.manifest),
        "started_utc": now(),
        "candidate": {"source_commit": args.source_commit, "sha256": sha256(args.candidate)},
        "host": {
            "system": platform.platform(),
            "machine": platform.machine(),
            "processor": subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"],
                                        capture_output=True, text=True).stdout.strip(),
            "logical_cpus": os.cpu_count(),
            "uptime_at_start": uptime(),
            "power_at_start": power(),
        },
        "tools": versions(args),
        "threads": args.threads,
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
                if name in SOUL and results["archive_sha256"] != digest:
                    raise RuntimeError(f"archives of {entry['file']} differ between runs")
                if results["archive_bytes"] != size:
                    results.setdefault("other_archive_bytes", []).append(size)
                results["encode"].append(encoded)
                results["decode"].append(decoded)
            print(f"[{repeat + 1}/{args.repeats}] {entry['file']}: " + " ".join(
                f"{name}={report['files'][entry['file']]['methods'][name]['archive_bytes']}"
                for name in names), flush=True)
    report["host"]["uptime_at_end"] = uptime()
    report["host"]["power_at_end"] = power()
    report["finished_utc"] = now()
    args.output.write_text(json.dumps(report, indent=1) + "\n")


def table(args):
    """Sizes of every file, then totals, speeds and memory of every method.

    Other work on the computer can only slow a run down, so the speeds use the
    fastest run of each file.
    """
    files = {}
    for path in args.results:
        for file, entry in json.loads(path.read_text())["files"].items():
            joined = files.setdefault(file, {"bytes": entry["bytes"], "methods": {}})
            for name, result in entry["methods"].items():
                known = joined["methods"].setdefault(name, {**result, "encode": [], "decode": []})
                if name in SOUL and known["archive_sha256"] != result["archive_sha256"]:
                    raise SystemExit(f"archives of {file} differ between results")
                known["encode"] += result["encode"]
                known["decode"] += result["decode"]
    order = [*SOUL, *GENERAL, *REFERENCES]
    found = {name for entry in files.values() for name in entry["methods"]}
    names = [name for name in order if name in found]
    size = {name: {file: files[file]["methods"][name]["archive_bytes"] for file in files}
            for name in names}
    total = {name: sum(size[name].values()) for name in names}
    raw = sum(entry["bytes"] for entry in files.values())

    def row(*cells):
        print("| " + " | ".join(str(cell) for cell in cells) + " |")

    main, general = names[0], [name for name in names if name in GENERAL]
    if general:
        row("File", "Input", *names, "against best general")
        row("---", *["---:"] * (len(names) + 2))
        for file, entry in files.items():
            best = min(size[name][file] for name in general)
            row(file, f"{entry['bytes']:,}", *(f"{size[name][file]:,}" for name in names),
                f"{100 * (size[main][file] / best - 1):+.1f}%")
        best = min(total[name] for name in general)
        row("**Total**", f"{raw:,}", *(f"{total[name]:,}" for name in names),
            f"{100 * (total[main] / best - 1):+.1f}%")
        print()
    row("Method", "Archive bytes", "Against `xz -9e`", "Mean of files", "Smaller than `xz -9e`",
        "Archive MB/s", "Restore MB/s", "Archive MiB", "Restore MiB")
    row("---", *["---:"] * 8)
    for name in names:
        results = [files[file]["methods"][name] for file in files]

        def speed(phase):
            return raw / 1e6 / sum(min(run["wall_seconds"] for run in result[phase])
                                   for result in results)

        def peak(phase):
            return max(run["peak_rss_bytes"] for result in results for run in result[phase]) / 2**20

        cells = ["", "", ""]
        if "xz-9e" in names and name != "xz-9e":
            other = size["xz-9e"]
            mean = sum(size[name][file] / other[file] for file in files) / len(files)
            won = sum(size[name][file] < other[file] for file in files)
            cells = [f"{100 * (total[name] / total['xz-9e'] - 1):+.1f}%",
                     f"{100 * (mean - 1):+.1f}%", f"{won} of {len(files)}"]
        row(name, f"{total[name]:,}", *cells, f"{speed('encode'):.2f}", f"{speed('decode'):.2f}",
            f"{peak('encode'):.0f}", f"{peak('decode'):.0f}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    load = commands.add_parser("fetch")
    load.add_argument("manifest", type=Path)
    load.add_argument("corpus", type=Path)
    measure = commands.add_parser("run")
    measure.add_argument("candidate", type=Path)
    measure.add_argument("manifest", type=Path)
    measure.add_argument("corpus", type=Path, help="directory holding the manifest's files")
    measure.add_argument("output", type=Path)
    measure.add_argument("--source-commit", required=True)
    measure.add_argument("--threads", type=int, default=1)
    measure.add_argument("--repeats", type=int, default=1)
    measure.add_argument("--zpaq", type=Path)
    measure.add_argument("--work", type=Path, help="directory for temporary archives")
    measure.add_argument("--methods", nargs="*")
    show = commands.add_parser("table")
    show.add_argument("results", type=Path, nargs="+")
    args = parser.parse_args()
    {"fetch": fetch, "run": run, "table": table}[args.command](args)


if __name__ == "__main__":
    main()
