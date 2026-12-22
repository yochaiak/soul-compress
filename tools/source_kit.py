"""Build a reproducible, vendored source kit from an exact Git commit."""

import argparse
import gzip
import hashlib
import json
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path, PurePosixPath


ROOT = Path(__file__).resolve().parents[1]
PROJECT = "soul-compress"
INVENTORY_NAME = "SOURCE-FILES.json"


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def snapshot(commit, archive_file, destination):
    subprocess.run(
        ["git", "archive", "--format=tar", f"--output={archive_file}", commit],
        cwd=ROOT,
        check=True,
    )
    with tarfile.open(archive_file, "r:") as source:
        for member in source:
            relative = PurePosixPath(member.name)
            if (
                relative.is_absolute()
                or ".." in relative.parts
                or "\\" in member.name
                or {".git", ".private", ".env", "target", "node_modules"}.intersection(relative.parts)
            ):
                raise ValueError(f"Review the source path {member.name!r}")
            target = destination.joinpath(*relative.parts)
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            if not member.isfile():
                raise ValueError(f"Only regular files can appear in a source kit: {member.name!r}")
            target.parent.mkdir(parents=True, exist_ok=True)
            with source.extractfile(member) as reader, target.open("xb") as writer:
                shutil.copyfileobj(reader, writer)
            target.chmod(0o755 if member.mode & 0o111 else 0o644)


def vendor(destination):
    for reserved in ("vendor", ".cargo/config", ".cargo/config.toml", INVENTORY_NAME):
        if (destination / reserved).exists():
            raise ValueError(f"The reviewed tree occupies the source-kit path {reserved!r}")

    config = subprocess.check_output(
        ["cargo", "vendor", "--locked", "--versioned-dirs", "vendor"],
        cwd=destination,
        text=True,
        encoding="utf-8",
    )
    vendored = tomllib.loads(config)["source"]["vendored-sources"]
    if vendored["directory"] != "vendor":
        raise ValueError("Cargo source replacement must point to the relative vendor path")
    config_path = destination / ".cargo/config.toml"
    config_path.parent.mkdir(exist_ok=True)
    config_path.write_bytes(config.encode("utf-8"))


def inventory(destination, commit):
    package = tomllib.loads((destination / "Cargo.toml").read_text(encoding="utf-8"))["package"]
    locked = tomllib.loads((destination / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    files = []
    for path in sorted(destination.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"Only regular files can appear in a source kit: {path.name!r}")
        if path.is_dir():
            continue
        stat = path.stat()
        files.append(
            {
                "path": path.relative_to(destination).as_posix(),
                "mode": "0755" if stat.st_mode & 0o111 else "0644",
                "bytes": stat.st_size,
                "sha256": digest(path),
            }
        )

    dependencies = [item for item in locked if "source" in item]
    manifest = {
        "project": package["name"],
        "version": package["version"],
        "git_commit": commit,
        "dependencies": dependencies,
        "files": files,
    }
    (destination / INVENTORY_NAME).write_bytes(
        (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode("utf-8")
    )
    return files


def write_archive(output, destination, files):
    members = [(item["path"], int(item["mode"], 8)) for item in files]
    members.append((INVENTORY_NAME, 0o644))
    raw = output.open("xb")
    try:
        with raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as zipped:
            with tarfile.open(fileobj=zipped, mode="w|", format=tarfile.PAX_FORMAT) as archive:
                for filename, mode in sorted(members):
                    path = destination / filename
                    entry = tarfile.TarInfo(f"{PROJECT}/{filename}")
                    entry.size = path.stat().st_size
                    entry.mode = mode
                    with path.open("rb") as data:
                        archive.addfile(entry, data)
    except BaseException:
        output.unlink(missing_ok=True)
        raise


def build(output, ref):
    commit = subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", f"{ref}^{{commit}}"],
        cwd=ROOT,
        text=True,
    ).strip()
    with tempfile.TemporaryDirectory(prefix="soul-compress-source-") as directory:
        scratch = Path(directory)
        destination = scratch / PROJECT
        destination.mkdir()
        snapshot(commit, scratch / "tracked.tar", destination)
        vendor(destination)
        files = inventory(destination, commit)
        write_archive(output, destination, files)
    print(f"{digest(output)}  {output.name}  ({len(files) + 1} files from {commit})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new tar.gz path")
    parser.add_argument("--ref", default="HEAD", help="Git commit, branch or tag to export")
    args = parser.parse_args()
    build(args.output, args.ref)


if __name__ == "__main__":
    main()
