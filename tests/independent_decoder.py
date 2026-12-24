#!/usr/bin/env python3
"""Check archives of all versions with Python readers independent of the Rust codec."""

import argparse
from io import BytesIO
import os
from pathlib import Path
import random
from struct import Struct
import subprocess
import sys
from tempfile import TemporaryDirectory
from zlib import crc32

# Also found when this file is loaded with `runpy.run_path`.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import independent_context_mixing as context_mixing
import independent_fast as fast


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
    magic = read_exact(archive, len(MAGIC))
    if magic == context_mixing.MAGIC:
        yield from context_mixing.decode(archive, max_output)
        return
    if magic == fast.MAGIC:
        yield from fast.decode(archive, max_output)
        return
    if magic != MAGIC:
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
            run(executable, "compress", input_path, "-o", candidate, "--method", "scope")
            run(executable, "compress", input_path, "-o", retry, "--method", "scope")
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


def context_mixing_samples():
    """Small generated inputs that reach every context set and sample layout."""
    rng = random.Random(29)
    words = "the archive keeps every Byte and a model learns what comes next".split()
    prose = "".join(rng.choice(words) + rng.choice(["  ", " ", ", ", ".\n"]) for _ in range(110))
    rows = "".join(f"{n},{n * n % 97};item|{n % 7}\t{n / 8}\n" for n in range(40))
    level, wave = 0, []
    for _ in range(300):
        level += rng.randrange(-900, 901) - level // 8
        wave.append(level)
    noise = bytes(rng.getrandbits(8) for _ in range(300))
    little = b"".join(value.to_bytes(2, "little", signed=True) for value in wave)
    big = b"".join((value * 70_000).to_bytes(4, "big", signed=True) for value in wave[:150])
    return {
        "empty": b"",
        "byte": b"\xc8",
        "prose": prose.encode(),
        "rows": rows.encode(),
        "little-endian": little,
        "big-endian": big,
        "noise": noise,
        "mixed": noise[:256] + prose.encode()[:300] + noise[:256] + little[:300],
    }


def self_test_context_mixing(executable):
    text, binary = (context_mixing.TEXT, 1, 0, 0, 0), (context_mixing.BINARY, 1, 0, 0, 0)
    record = context_mixing.RECORD
    structures = {
        "prose": [text, binary, (record, 1, 0, 0, 0)],
        "rows": [(record, 3, 17, 0, 0), text],
        "little-endian": [(record, 2, 0, 1, 0), (record, 8, 64, 1, 0), (record, 2, 6, 1, 1)],
        "big-endian": [(record, 4, 0, 2, 1), (record, 32, 128, 2, 1), (record, 4, 12, 2, 0)],
        "mixed": [binary, text, (record, 6, 5, 1, 0)],
    }
    samples = context_mixing_samples()
    with TemporaryDirectory() as directory:
        root = Path(directory)
        output = root / "restored.bin"
        for name, source in samples.items():
            source_path = root / f"{name}.bin"
            source_path.write_bytes(source)
            candidate = root / f"candidate-{name}.soul"
            run(executable, "compress", source_path, "-o", candidate, "--method", "cm")
            compare(BytesIO(candidate.read_bytes()), BytesIO(source))
            analyzed = run(executable, "analyze", source_path, "--method", "cm").stdout
            if analyzed != run(executable, "inspect", candidate).stdout:
                raise ValueError(f"analysis and inspection reported different sizes for {name}")

            fixture = root / f"fixture-{name}.soul"
            written = context_mixing.encode(source, 8, 8, structures.get(name, [text]))
            fixture.write_bytes(written)
            run(executable, "decompress", fixture, "-o", output, "--max-output", len(source))
            if output.read_bytes() != source:
                raise ValueError(f"candidate changed independent context-mixing fixture {name}")
            output.unlink()

        whole = (root / "fixture-mixed.soul").read_bytes()
        stored = context_mixing.encode(samples["noise"][:5], 8, 8, [text])
        malformed = {
            "model": whole[:8] + b"\x02" + whole[9:],
            "memory": whole[:9] + b"\x14" + whole[10:],
            "frame-size": whole[:10] + b"\x07" + whole[11:],
            "payload": whole[:300] + bytes([whole[300] ^ 16]) + whole[301:],
            "checksum": whole[:-1] + bytes([whole[-1] ^ 1]),
            "truncated": whole[:-1],
            "trailing": whole + b"\0",
            "reserved-flag": stored[:11] + bytes([stored[11] | 128]) + stored[12:],
            "context-set": stored[:11] + bytes([stored[11] | 3]) + stored[12:],
            "sample-width": stored[:11] + bytes([stored[11] | 16]) + stored[12:],
            "long-varint": stored[:12] + b"\x85\0" + stored[13:],
            "coded-expansion": stored[:11] + b"\x08\x05\x05" + stored[13:],
        }
        for name, archive in malformed.items():
            try:
                b"".join(decode(BytesIO(archive)))
            except ValueError:
                pass
            else:
                raise ValueError(f"independent reader accepted malformed archive {name}")
            path = root / f"malformed-{name}.soul"
            path.write_bytes(archive)
            run(executable, "decompress", path, "-o", output, success=False)
            if output.exists():
                raise ValueError(f"candidate produced output for malformed archive {name}")
    print(f"Verified {len(samples)} context-mixing inputs in both directions and "
          f"{len(malformed)} rejected archives.")


def fast_samples():
    """Small generated inputs for every part of the version 3 model."""
    samples = context_mixing_samples()
    rng = random.Random(31)
    prose, rows = samples["prose"], samples["rows"]
    lines = bytearray((prose + rows) * 7)
    for place in range(900, len(lines), 1100):
        lines[place] ^= 1
    code = bytearray()
    for _ in range(300):
        place = len(code)
        code += rng.choice([b"\x48\x89\xe5", b"\x0f\xb6\xc0\x90", b"\xc3\xcc"])
        code += b"\xe8" + (rng.randrange(0, 9000, 1000) - place).to_bytes(4, "little", signed=True)
    calls = b"".join((0x94000000 | (rng.randrange(0, 900, 90) - i) & 0x3FFFFFF).to_bytes(4, "little")
                     if i % 3 else (0x90000000 | i % 32).to_bytes(4, "little") for i in range(700))
    return {**samples, "repeats": bytes(lines), "x86": bytes(code), "arm64": calls,
            "raw-chunk": bytes(rng.getrandbits(8) for _ in range(fast.CHUNK)) + rows + prose}


def self_test_fast(executable):
    rng = random.Random(37)

    def plan(size, transform=fast.NONE):
        """A plan with random contexts, lengths and evidence."""
        def pick(count):
            return bytes(rng.sample(sorted(fast.CONTEXTS), count))

        return fast.Plan(
            pick(size.contexts), bytes([rng.randrange(1, 9)]) + pick(size.runs - 1), pick(4),
            bytes(rng.randrange(64, 160) for _ in range(2 * (size.contexts + size.runs))),
            rng.randrange(1, 40), rng.choice([0, 1, 16, 17, 300]), transform)

    transforms = {"x86": fast.X86, "arm64": fast.ARM64}
    samples = fast_samples()
    used = set()
    with TemporaryDirectory() as directory:
        root = Path(directory)
        output = root / "restored.bin"
        for number, (name, source) in enumerate(samples.items()):
            source_path = root / f"{name}.bin"
            source_path.write_bytes(source)
            for level in (1, 2) if name in ("prose", "rows", "x86") else (1 + number % 2,):
                method = ("--method", "fast", "--level", level)
                candidate = root / f"candidate-{name}-{level}.soul"
                run(executable, "compress", source_path, "-o", candidate, *method)
                compare(BytesIO(candidate.read_bytes()), BytesIO(source))
                analyzed = run(executable, "analyze", source_path, *method, "--threads", 1).stdout
                if analyzed != run(executable, "inspect", candidate).stdout:
                    raise ValueError(f"analysis and inspection reported different sizes for {name}")

            for size in (fast.SMALL, fast.LARGE):
                choice = plan(size, transforms.get(name, fast.NONE))
                used |= {*choice.contexts, *choice.runs, *choice.direct}
                raw = {0} if name == "raw-chunk" else ()
                fixture = root / f"fixture-{name}-{size.contexts}.soul"
                fixture.write_bytes(fast.encode(source, 16, [choice], raw))
                run(executable, "decompress", fixture, "-o", output, "--max-output", len(source))
                if output.read_bytes() != source:
                    raise ValueError(f"candidate changed independent version 3 fixture {name}")
                output.unlink()
        if used != set(fast.CONTEXTS):
            raise ValueError(f"fixtures without contexts {set(fast.CONTEXTS) - used}")

        # Without a row, context 46 holds the last byte twice. Its slots collide in this input,
        # so that a reader with another value for it fails.
        short = bytes((index * 37 + rng.getrandbits(3)) & 255 for index in range(1000))
        choice = fast.Plan(bytes([46] * 8), bytes([1, 46, 46]), bytes([46] * 4), bytes([154] * 22))
        archive = fast.encode(short, 16, [choice])
        if archive[10] & 1:
            raise ValueError("the version 3 fixture without a row is stored and tests nothing")
        fixture = root / "fixture-no-row.soul"
        fixture.write_bytes(archive)
        run(executable, "decompress", fixture, "-o", output)
        if output.read_bytes() != short:
            raise ValueError("candidate changed the independent version 3 fixture without a row")
        output.unlink()

        whole = (root / "fixture-prose-8.soul").read_bytes()
        stored = fast.encode(samples["noise"][:5], 16, [])
        malformed = {
            "model": whole[:8] + b"\x02" + whole[9:],
            "frame-size": whole[:9] + b"\x0f" + whole[10:],
            "reserved-flag": whole[:10] + bytes([whole[10] | 8]) + whole[11:],
            "transform": whole[:10] + bytes([whole[10] | 48]) + whole[11:],
            "item": whole[:13] + b"\0" + whole[14:],
            "payload": whole[:-40] + bytes([whole[-40] ^ 16]) + whole[-39:],
            "checksum": whole[:-1] + bytes([whole[-1] ^ 1]),
            "truncated": whole[:-1],
            "trailing": whole + b"\0",
            "stored-flag": stored[:10] + bytes([stored[10] | 4]) + stored[11:],
            "long-varint": stored[:11] + b"\x85\0" + stored[12:],
            "empty-coded": stored[:10] + b"\x02\0" + stored[12:],
        }
        for name, archive in malformed.items():
            try:
                b"".join(decode(BytesIO(archive)))
            except ValueError:
                pass
            else:
                raise ValueError(f"independent reader accepted malformed archive {name}")
            path = root / f"malformed-{name}.soul"
            path.write_bytes(archive)
            run(executable, "decompress", path, "-o", output, success=False)
            if output.exists():
                raise ValueError(f"candidate produced output for malformed archive {name}")
    print(f"Verified {len(samples)} version 3 inputs in both directions with all "
          f"{len(fast.CONTEXTS)} contexts and {len(malformed)} rejected archives.")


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
        self_test_context_mixing(args.executable.resolve())
        self_test_fast(args.executable.resolve())


if __name__ == "__main__":
    main()
