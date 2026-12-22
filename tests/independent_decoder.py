#!/usr/bin/env python3
"""Check v1 archives with a Python reader independent of the Rust codec."""

import argparse
from io import BytesIO
import os
from pathlib import Path
import random
from struct import Struct
import subprocess
from tempfile import TemporaryDirectory
from zlib import crc32


MAGIC = b"SOULCMP\x01"
BLOCK_LIMIT = 65536
SCALE = 3 * 4**17
UINT32 = Struct("<I")
RECORD = Struct("<qq")


def outward(incoming, resident):
    """Return the two spins on the fixed grid after the published WEAK contact."""
    gap = incoming - resident
    if gap < 0:
        second, first = outward(resident, incoming)
        return first, second
    if 3 * gap <= 4 * SCALE:
        left, right = incoming + 3 * resident, 3 * incoming + resident
    elif 7 * gap <= 12 * SCALE:
        left = 7 * incoming - 3 * resident - 8 * SCALE
        right = 7 * resident - 3 * incoming + 8 * SCALE
    elif gap <= 2 * SCALE:
        left, right = 4 * (resident + SCALE), 4 * (incoming - SCALE)
    else:
        left, right = 4 * (incoming - SCALE), 4 * (resident + SCALE)
    if left % 4 or right % 4:
        raise ValueError("contact left the exact Scope coordinate grid")
    return left // 4, right // 4


def replay_scope(commands, count):
    output = bytearray()
    for index in range(count):
        if index % 16 == 0:
            first = second = 0
        positive = commands[index // 8] & (1 << (index % 8))
        drive = 4 * SCALE // 3
        carrier, first = outward(drive if positive else -drive, first)
        _, second = outward(carrier, second)
        output.extend(RECORD.pack(first, second))
    return bytes(output)


def read_exact(stream, length):
    data = stream.read(length)
    if len(data) != length:
        raise ValueError("unexpected end of stream")
    return data


def read_uint(stream):
    return UINT32.unpack(read_exact(stream, UINT32.size))[0]


def decode(archive, max_output=None):
    """Yield complete verified blocks and check the terminal stream checksum."""
    if read_exact(archive, len(MAGIC)) != MAGIC:
        raise ValueError("invalid archive format")
    checksum = 0
    total = 0
    short = False
    while length := read_uint(archive):
        if length > BLOCK_LIMIT or short:
            raise ValueError("invalid block length")
        short = length < BLOCK_LIMIT
        total += length
        if max_output is not None and total > max_output:
            raise ValueError("output limit exceeded")
        kind = read_exact(archive, 1)
        if kind == b"\x00":
            data = read_exact(archive, length)
        elif kind == b"\x01":
            count, extra = divmod(length, RECORD.size)
            if extra:
                raise ValueError("incomplete Scope coordinate record")
            payload = read_exact(archive, (count + 7) // 8)
            if count % 8 and payload[-1] >> (count % 8):
                raise ValueError("nonzero Scope padding")
            data = replay_scope(payload, count)
        else:
            raise ValueError("unknown block representation")
        if read_uint(archive) != crc32(data):
            raise ValueError("block checksum mismatch")
        checksum = crc32(data, checksum)
        yield data
    if read_uint(archive) != checksum:
        raise ValueError("stream checksum mismatch")
    if archive.read(1):
        raise ValueError("trailing archive bytes")


def compare(archive, expected):
    for data in decode(archive):
        if read_exact(expected, len(data)) != data:
            raise ValueError("decoded archive and source differ")
    if expected.read(1):
        raise ValueError("source is longer than decoded archive")


def make_block(data, payload=None):
    if payload is None:
        kind = b"\x00"
        payload = data
    else:
        kind = b"\x01"
    return UINT32.pack(len(data)) + kind + payload + UINT32.pack(crc32(data))


def make_end(data):
    return UINT32.pack(0) + UINT32.pack(crc32(data))


def run(executable, *arguments, success=True, timeout=30):
    result = subprocess.run(
        [str(executable), *(str(arg) for arg in arguments)],
        capture_output=True,
        text=True,
        check=False,
        timeout=timeout,
    )
    if (result.returncode == 0) != success:
        raise ValueError(f"unexpected result for {arguments}: {result.stderr}")
    return result


def self_test(executable):
    rng = random.Random(173)
    commands = bytes(rng.getrandbits(8) for _ in range(BLOCK_LIMIT // RECORD.size // 8))
    full_scope = replay_scope(commands, BLOCK_LIMIT // RECORD.size)
    full_literal = bytes(rng.getrandbits(8) for _ in range(BLOCK_LIMIT))
    partial_commands = b"\xa6\x01"
    partial_scope = replay_scope(partial_commands, 9)
    partial_block = make_block(partial_scope, partial_commands)
    full_scope_block = make_block(full_scope, commands)
    full_literal_block = make_block(full_literal)

    valid = {
        "empty": (b"", MAGIC + make_end(b"")),
        "literal": (b"three", MAGIC + make_block(b"three") + make_end(b"three")),
        "partial": (partial_scope, MAGIC + partial_block + make_end(partial_scope)),
        "mixed": (
            full_scope + full_literal + partial_scope,
            MAGIC + full_scope_block + full_literal_block + partial_block
            + make_end(full_scope + full_literal + partial_scope),
        ),
    }
    malformed = {
        "version": MAGIC[:-1] + b"\xff" + make_end(b""),
        "unknown-kind": MAGIC + UINT32.pack(1) + b"\x02",
        "block-limit": MAGIC + UINT32.pack(BLOCK_LIMIT + 1),
        "uneven-coordinates": MAGIC + UINT32.pack(RECORD.size + 1) + b"\x01",
        "padding": MAGIC + make_block(partial_scope, b"\xa6\x81") + make_end(partial_scope),
        "block-crc": MAGIC + partial_block[:-1] + bytes([partial_block[-1] ^ 1])
        + make_end(partial_scope),
        "stream-crc": MAGIC + partial_block + make_end(b""),
        "early-short-block": MAGIC + partial_block + full_scope_block
        + make_end(partial_scope + full_scope),
        "reordered-blocks": MAGIC + full_literal_block + full_scope_block
        + make_end(full_scope + full_literal),
        "truncated": valid["mixed"][1][:-1],
        "trailing": valid["mixed"][1] + b"\x00",
    }

    with TemporaryDirectory() as directory:
        root = Path(directory)
        output = root / "restored.bin"
        for name, (source, fixture) in valid.items():
            input_path = root / f"{name}.bin"
            input_path.write_bytes(source)
            reference_archive = root / f"fixture-{name}.soul"
            reference_archive.write_bytes(fixture)
            compare(BytesIO(fixture), BytesIO(source))
            run(executable, "verify", reference_archive, "--max-output", len(source) + 1)
            run(executable, "decompress", reference_archive, "-o", output)
            if output.read_bytes() != source:
                raise ValueError(f"candidate changed independent fixture {name}")
            run(executable, "decompress", reference_archive, "-o", output, success=False)
            if output.read_bytes() != source:
                raise ValueError(f"candidate overwrote the existing file for {name}")
            output.unlink()

            candidate = root / f"candidate-{name}.soul"
            retry = root / f"retry-{name}.soul"
            run(executable, "compress", input_path, "-o", candidate)
            run(executable, "compress", input_path, "-o", retry)
            written = candidate.read_bytes()
            if written != retry.read_bytes():
                raise ValueError(f"candidate encoded the same input inconsistently for {name}")
            compare(BytesIO(written), BytesIO(source))
            if written != fixture:
                raise ValueError(f"candidate did not select the expected framing for {name}")

        for name, fixture in malformed.items():
            try:
                b"".join(decode(BytesIO(fixture)))
            except ValueError:
                pass
            else:
                raise ValueError(f"independent reader accepted malformed fixture {name}")
            archive = root / f"{name}.soul"
            archive.write_bytes(fixture)
            run(executable, "verify", archive, success=False)
            run(executable, "decompress", archive, "-o", output, success=False)
            if output.exists():
                raise ValueError(f"candidate produced output for malformed fixture {name}")

        limit = len(partial_scope) - 1
        try:
            b"".join(decode(BytesIO(valid["partial"][1]), limit))
        except ValueError:
            pass
        else:
            raise ValueError("independent reader ignored the output limit")
        run(executable, "decompress", root / "fixture-partial.soul", "-o", output,
            "--max-output", limit, success=False)
        if output.exists():
            raise ValueError("candidate exceeded the output limit")

        default_source = root / "default name.bin"
        default_archive = root / "default name.bin.soul"
        default_source.write_bytes(partial_scope)
        run(executable, "compress", default_source)
        analyzed = run(executable, "analyze", default_source).stdout
        inspected = run(executable, "inspect", default_archive).stdout
        if analyzed != inspected:
            raise ValueError("analysis and archive inspection reported different sizes")
        run(executable, "decompress", default_archive, success=False)
        if default_source.read_bytes() != partial_scope:
            raise ValueError("default destination replaced the original source")
        default_source.rename(root / "original.bin")
        run(executable, "decompress", default_archive)
        if default_source.read_bytes() != partial_scope:
            raise ValueError("the archive did not recreate the default destination")

        if hasattr(os, "mkfifo"):
            pipe = root / "named pipe"
            os.mkfifo(pipe)
            try:
                run(executable, "verify", pipe, success=False, timeout=3)
            except subprocess.TimeoutExpired as error:
                raise ValueError("candidate did not reject a named pipe promptly") from error
            print("Rejected named-pipe input without waiting for a writer.")

    print(f"Verified {len(valid)} bidirectional fixtures, {len(malformed)} rejected archives, "
          "deterministic bytes, output limits, default paths and safe file handling.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check", help="compare an archive against expected source bytes")
    check.add_argument("archive", type=Path)
    check.add_argument("source", type=Path)
    test = commands.add_parser("self-test", help="cross-check a built Rust CLI")
    test.add_argument("executable", type=Path)
    args = parser.parse_args()
    if args.command == "check":
        with args.archive.open("rb") as archive, args.source.open("rb") as source:
            compare(archive, source)
    else:
        self_test(args.executable.resolve())


if __name__ == "__main__":
    main()
