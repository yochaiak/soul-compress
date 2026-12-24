"""Version 3 archives in Python, written from docs/FORMAT.md independently of the Rust codec.

The constant tables are read from that document, so it has to be complete. The
code favours plain statements of the specification over speed and handles a few
kilobytes per second. The writer takes the plan of each frame from its caller,
so it can produce frames that the Rust encoder would never choose.
"""

from pathlib import Path
import re
from struct import Struct
from zlib import crc32

MAGIC = b"SOULCMP\x03"
UINT32 = Struct("<I")
UINT64 = Struct("<Q")
MASK32 = 2**32 - 1
MASK64 = 2**64 - 1
A = 0x9E3779B97F4A7C15
B = 0xD6E8FEB86659FD93
D = 0x123456789ABCDEF1
M = 0x2F0B4C472F0B4C47
CHUNK = 65536
LOWEST = 2**31
NONE, X86, ARM64 = range(3)


class Size:
    def __init__(self, contexts, runs, slot_bits, first_bits, run_bits, row_bits):
        self.contexts, self.runs = contexts, runs
        self.slot_bits, self.first_bits = slot_bits, first_bits
        self.run_bits, self.row_bits = run_bits, row_bits
        self.inputs = contexts + runs + 1


SMALL, LARGE = Size(8, 3, 15, 20, 16, 13), Size(16, 7, 17, 21, 16, 14)


class Plan:
    """The fields of a frame head that direct the model."""

    def __init__(self, contexts, runs, direct, codes, item=1, row=0, transform=NONE):
        self.contexts, self.runs, self.direct = contexts, runs, direct
        self.codes = codes
        self.item, self.row = item, row
        self.transform = transform
        self.size = SMALL if len(contexts) == SMALL.contexts else LARGE

    def head(self):
        numbers = [*self.contexts, *self.runs, *self.direct, *self.codes]
        return bytes([self.item]) + varint(self.row) + bytes(numbers)


def document():
    """The constant tables of the specification."""
    path = Path(__file__).resolve().parent.parent / "docs" / "FORMAT.md"
    text = path.read_text(encoding="utf-8")
    text = text[text.index("# SOUL Compress archive format version 3"):]

    contexts = {}
    begin = text.index("| Source | Numbers and masks |")
    for line in text[begin:text.index("\n\n", begin)].splitlines()[2:]:
        _, source, masks, _ = (cell.strip() for cell in line.split("|"))
        for number, mask in re.findall(r"(\d+): `([0-9a-f]+)`", masks):
            contexts[int(number)] = source.strip("`"), int(mask, 16)

    def numbers(name):
        begin = text.index("```text\n", text.index(f"`{name}`:")) + 8
        rows = text[begin:text.index("```", begin)].splitlines()
        return [[int(number) for number in row.split()] for row in rows]

    def flat(name):
        return sum(numbers(name), [])

    return (contexts, flat("CHILD"), flat("HIT"), flat("MISS"), flat("MATCH"), flat("SCALE"),
            numbers("CONTEXT"), numbers("RUN"))


CONTEXTS, CHILD, HIT, MISS, MATCH, SCALE, CONTEXT_CURVES, RUN_CURVES = document()


def clamp(value, low, high):
    return low if value < low else high if value > high else value


def sat(value):
    return clamp(value, -32768, 32767)


def signed(value, bits):
    value &= (1 << bits) - 1
    return value - (1 << bits) if value >> (bits - 1) else value


def hashed(value):
    return (value * A + B) & MASK64


def curve(curves, code):
    scale = SCALE[code >> 4]
    return [clamp((value * scale + 32) >> 6, -112, 112) for value in curves[code & 15]]


def character_class(c):
    if 97 <= c <= 122:
        return 1
    if 65 <= c <= 90:
        return 2
    if 48 <= c <= 57:
        return 3
    if c in b" \t":
        return 4
    if c in b"\n\r":
        return 5
    return 6 if c < 32 else 7 if c >= 128 else 0


class Text:
    """The bytes of a frame so far and the summaries that contexts refer to."""

    def __init__(self, item, row):
        self.data = bytearray()
        self.item, self.row = item, row
        self.after1, self.after2 = {}, {}
        self.restart()

    def restart(self):
        self.words = (0, 0, 0)
        self.classes = self.marks = self.start = 0
        self.line = self.previous = len(self.data)
        self.above, self.fields = {}, {}
        self.begin_field(0)

    def begin_field(self, number):
        self.field, self.prefix, self.origin = number, 0, len(self.data)
        if number < 64:
            self.fields[number] = self.origin

    def back(self, distance):
        if distance == 0 or distance > len(self.data):
            return 0
        return self.data[-distance]

    @property
    def recent(self):
        return int.from_bytes(self.data[-8:], "big")

    def before_line(self, position):
        return self.data[position] if position < self.line else 0

    def append(self, c):
        one, two = self.recent & 0xFF, self.recent & 0xFFFF
        self.after1[one] = (self.after1.get(one, 0) << 8 | c) & MASK32
        self.after2[two] = (self.after2.get(two, 0) << 8 | c) & MASK32
        self.data.append(c)
        kind = character_class(c)
        self.classes = (self.classes << 3 | kind) & MASK32
        word0, word1, word2 = self.words
        if kind in (1, 2, 7):
            small = c + 32 if kind == 2 else c
            self.words = ((word0 + small + 1) * M & MASK64, word1, word2)
        elif word0:
            self.words = (0, word0, word1)
        if kind not in (1, 2, 3, 7):
            self.marks = (self.marks << 8 | c) & MASK32

        position = len(self.data)
        if c == 10:
            self.previous, self.line = self.line, position
            self.start = 0
            self.above, self.fields = self.fields, {}
            self.begin_field(0)
            return
        if position - self.line <= 4:
            self.start = self.start << 8 | c
        if c in b",;\t|":
            self.begin_field(self.field + 1)
        else:
            self.prefix = (self.prefix + c + 1) * M & MASK64

    def value(self, number):
        source, mask = CONTEXTS[number]
        return self.source(source) & mask

    def source(self, name):
        r, p = self.recent, len(self.data)
        r1, r2 = r & 255, r >> 8 & 255
        word0, word1, word2 = self.words
        if name == "last":
            return r
        if name == "word":
            return word0
        if name == "pair":
            return word0 ^ (word1 * D & MASK64)
        if name == "gap":
            return word0 ^ (word2 * D & MASK64)
        if name == "after":
            after2 = self.after2.get(r & 0xFFFF, 0)
            return self.after1.get(r1, 0) & 0xFFFFFF | r1 << 24 | after2 << 32
        if name == "class":
            return self.classes & 0xFFFFFF | r1 << 24
        if name == "place":
            return p & 255 | (r << 8 & MASK64)
        if name == "line":
            up = self.before_line(self.previous + p - self.line)
            return min(p - self.line, 255) | up << 8 | r1 << 16 | self.start << 32
        if name == "marks":
            return self.marks | (word0 << 32 & MASK64)
        if name == "field":
            return self.prefix ^ (self.field << 48 & MASK64)
        if name == "cell":
            a = b = 0
            if min(self.field, 63) in self.above:
                q = self.above[min(self.field, 63)] + p - self.origin
                a, b = self.before_line(q), self.before_line(q + 1)
            return a | b << 8 | r1 << 16
        item, row = self.item, self.row
        west, west2 = self.back(item), self.back(2 * item)
        north = northwest = column = 0
        if row:
            north, northwest, column = self.back(row), self.back(row + item), p % row
        if name == "row":
            around = (self.back(row - 1), self.back(row + 1), self.back(2 * row)) if row else (0, r1, 0)
            return (north | r1 << 8 | r2 << 16 | around[0] << 24 | around[1] << 32
                    | around[2] << 40 | column << 48)
        if name == "item":
            return p % item | west << 8 | west2 << 16 | r1 << 24 | r2 << 32 | north << 40
        assert name == "slope"
        return (p % item | ((north + west - northwest) & 255) << 8
                | ((west - northwest) & 0xF8) << 16 | ((2 * west - west2 + 256) & 0x3FF) << 32)


class Places:
    """Where the contexts of one byte are looked up."""

    def __init__(self, model):
        text, plan, size = model.text, model.plan, model.plan.size
        self.slots = []
        for number in plan.contexts:
            h = hashed(text.value(number))
            tag = h >> 14 & 0xE0E0E0E0
            self.slots.append((h >> (64 - size.slot_bits), tag))
        self.rows = [hashed(text.value(number)) >> (64 - size.row_bits) for number in plan.direct]
        self.runs = []
        for i, number in enumerate(plan.runs):
            h = hashed(text.value(number))
            if i == 0:
                known = text.recent >> 8 & ((1 << 8 * (number - 1)) - 1)
                index = 8 * (hashed(known) >> (67 - size.first_bits)) + (h >> 61)
            else:
                index = h >> (64 - size.run_bits)
            tag = h >> 24 & 0xFFFF
            entry = model.runs.get((i, index), (0, 0, 0, 0))
            byte, state, position = entry[1:] if entry[0] == tag else (0, 0, entry[3])
            self.runs.append(((i, index), tag, byte, state, position))
        self.last = text.recent & 255, text.recent >> 8 & 255


class Model:
    def __init__(self, plan):
        size = plan.size
        self.plan = plan
        self.text = Text(plan.item, plan.row)
        self.slots, self.runs, self.rows = {}, {}, {}
        self.f = {i: [4096] * size.inputs for i in range(16)}
        self.g, self.h = {}, {}
        self.source = self.length = 0
        self.long = [32600 << 16] * 4
        self.dither = 0
        each = size.contexts + size.runs
        self.curves = []
        for half in range(2):
            codes = plan.codes[half * each:(half + 1) * each]
            self.curves.append([curve(CONTEXT_CURVES if i < size.contexts else RUN_CURVES, code)
                                for i, code in enumerate(codes)])

    def code(self, coder):
        """Pass one byte through `coder`, which picks a symbol from a list of widths."""
        text = self.text
        asked = watched = False
        if self.length >= 24:
            k = min((self.length // 24).bit_length() - 1, 3)
            expected = text.data[self.source]
            if self.long[k] >= 32735 << 16:
                width = self.long[k] >> 16
                right = coder([width, 32768 - width], lambda byte: int(byte != expected)) == 0
                self.follow(k, right)
                if right:
                    self.length += 1
                    self.source += 1
                    text.append(expected)
                    return
                self.length = 0
                asked = True
            else:
                watched = True

        places = Places(self)
        upper = self.half(0, None, places, coder)
        lower = self.half(1, upper, places, coder)
        byte = upper << 4 | lower
        self.advance(places, byte)
        text.append(byte)
        if asked and self.length == 0:
            self.length = 1
        if watched:
            self.follow(k, expected == byte)

    def follow(self, k, right):
        if right:
            self.long[k] += ((32760 << 16) - self.long[k]) >> 7
        else:
            self.long[k] -= (self.long[k] - (8 << 16)) >> 7

    def half(self, half, upper, places, coder):
        plan, size = self.plan, self.plan.size
        child = CHILD[upper] if half else 0
        expects = (lambda b: b >> 4) if half == 0 else (lambda b: b & 15 if b >> 4 == upper else None)

        # Evidence of every input for each of the sixteen values.
        evidence, slots = [], []
        for i, (index, tag) in enumerate(places.slots):
            key = i, index ^ child
            found, states = self.slots.get(key, (0, [0] * 16))
            if found != tag:
                states = [0] * 16
            slots.append((key, tag, states))
            evidence.append([self.curves[half][i][state] for state in states])
        for i, (_, _, byte, state, _) in enumerate(places.runs):
            value = self.curves[half][size.contexts + i][state]
            evidence.append([value if s == expects(byte) else 0 for s in range(16)])
        predicted = expects(self.text.data[self.source]) if self.length else None
        value = MATCH[min(self.length, 64)]
        evidence.append([value if s == predicted else 0 for s in range(16)])

        weights = self.weights(half, upper, places, predicted)
        rows = []
        for i, index in enumerate(places.rows):
            rows.append(self.rows.setdefault((i, index ^ child), [0] * 16))
        scores = []
        for s in range(16):
            sums = [(rows[0][s] >> 3) + (rows[1][s] >> 3) + (rows[2][s] >> 2) + (rows[3][s] >> 2), 0, 0, 0]
            for i, values in enumerate(evidence):
                f, g, h = (vector[i] for vector in weights)
                weight = sat(sat(f + g) + h)
                sums[i % 4] = sat(sums[i % 4] + ((64 * values[s] * weight + 16384) >> 15))
            scores.append(sat(sat(sums[0] + sums[1]) + sat(sums[2] + sums[3])))
        widths = distribution(scores)

        symbol = coder(widths, (lambda byte: byte >> 4) if half == 0 else (lambda byte: byte & 15))
        self.learn(symbol, widths, evidence, weights, rows, slots)
        return symbol

    def weights(self, half, upper, places, predicted):
        limits = (1, 8, 12, 16, 24, 32, 64)
        kind = sum(self.length >= limit for limit in limits)
        inputs = self.plan.size.inputs
        r1, r2 = places.last
        if half == 0:
            f, g, h = kind, r1, r2
        else:
            f = 8 + (kind if predicted is not None else 0)
            g, h = (256 + 16 * upper + (r >> 4) for r in (r1, r2))
        return (self.f[f], self.g.setdefault(g, [0] * inputs), self.h.setdefault(h, [0] * inputs))

    def learn(self, symbol, widths, evidence, weights, rows, slots):
        self.dither = (self.dither + 0x9E3779B9) & MASK32
        d = self.dither >> 16
        p = len(self.text.data)
        n = 5 + (p >= 8192) + (p >= 65536)
        g = []
        for s, width in enumerate(widths):
            gradient = (32753 if s == symbol else 1) - width
            g.append(sat(gradient + (d >> 8)) >> 8)
        for i, values in enumerate(evidence):
            agreement = sum(value * change for value, change in zip(values, g))
            assert -32768 <= agreement <= 32767
            step = sat(agreement + d % (1 << n)) >> n
            for vector in weights:
                vector[i] = sat(vector[i] + step)
        for row in rows:
            for s in range(16):
                row[s] = sat(row[s] + (g[s] << (7 - n)))
        for key, tag, states in slots:
            states = [HIT[state] if s == symbol else MISS[state] for s, state in enumerate(states)]
            self.slots[key] = tag, states

    def advance(self, places, byte):
        """The runs and the match learn a byte that is about to be appended."""
        data = self.text.data
        position = len(data)
        candidate = None
        for i, (key, tag, seen, state, earlier) in enumerate(places.runs):
            if i == 0 and state and seen == byte:
                candidate = earlier + 1
            if state == 0:
                state = 1
            elif seen == byte:
                state = state & 32 | min((state & 31) + 1, 31)
            else:
                state = 33
            self.runs[key] = tag, byte, state, position

        if self.length and data[self.source] == byte:
            self.length += 1
        else:
            self.length = int(self.length >= 16)
        if candidate is not None and self.length < 7:
            equal = 0
            while (equal < 32 and equal < candidate - 1
                   and data[candidate - 2 - equal] == data[position - 1 - equal]):
                equal += 1
            self.source, self.length = candidate, 1 + equal
        else:
            self.source += 1
            if self.length == 5:
                self.length = 7

    def skip(self, chunk):
        """Go on after a chunk of raw bytes."""
        self.text.data += chunk
        self.text.restart()
        self.length = 0


def distribution(scores):
    best = max(scores)
    parts = []
    for score in scores:
        z = best - score
        parts.append((32767 - ((z & 511) << 5)) >> (z >> 9))
    scale = (32752 << 15) // sum(parts)
    widths = [1 + (part * scale >> 15) for part in parts]
    widths[15] = 32768 - sum(widths[:15])
    return widths


class Reader:
    """Takes the symbols of one chunk from its words."""

    def __init__(self, stream, words):
        self.state = UINT64.unpack(read_exact(stream, 8))[0]
        if self.state < LOWEST:
            raise ValueError("invalid state of the entropy coder")
        self.words = iter(Struct("<%dI" % words).unpack(read_exact(stream, 4 * words)))

    def __call__(self, widths, _):
        v = self.state % 2**15
        start = symbol = 0
        while v >= start + widths[symbol]:
            start += widths[symbol]
            symbol += 1
        self.state = widths[symbol] * (self.state >> 15) + v - start
        if self.state < LOWEST:
            word = next(self.words, None)
            if word is None:
                raise ValueError("a chunk ends early")
            self.state = self.state << 32 | word
        return symbol

    def finish(self):
        if self.state != LOWEST or next(self.words, None) is not None:
            raise ValueError("a chunk has not been used completely")


class Writer:
    """Collects the intervals of one chunk and codes them backwards."""

    def __init__(self):
        self.intervals = []
        self.byte = None

    def __call__(self, widths, symbol_of):
        symbol = symbol_of(self.byte)
        self.intervals.append((sum(widths[:symbol]), widths[symbol]))
        return symbol

    def finish(self):
        state, words = LOWEST, []
        for start, width in reversed(self.intervals):
            if state >= width << 48:
                words.append(UINT32.pack(state & MASK32))
                state >>= 32
            state = (state // width << 15) + state % width + start
        return varint(len(words) + 1) + UINT64.pack(state) + b"".join(reversed(words))


def transformed(data, transform, sign):
    """Add the position to branch distances, or subtract it with sign -1."""
    data = bytearray(data)
    if transform == X86:
        places = range(len(data) - 4)
        for p in reversed(places) if sign > 0 else places:
            if data[p] in (0xE8, 0xE9) and data[p + 4] in (0, 255):
                value = signed(UINT32.unpack_from(data, p + 1)[0] + sign * p, 25)
                UINT32.pack_into(data, p + 1, value & MASK32)
    elif transform == ARM64:
        for i in range(len(data) // 4):
            v = UINT32.unpack_from(data, 4 * i)[0]
            if v >> 26 == 0x25:
                v = 0x25 << 26 | (v + sign * i) % 2**26
            elif v & 0x9F000000 == 0x90000000:
                q = signed((v >> 5 & 0x7FFFF) << 2 | (v >> 29 & 3), 21)
                if -(2**17) <= q < 2**17:
                    q = signed(q + sign * (i >> 10), 18)
                    v = v & 0x9F00001F | (q & 3) << 29 | (q >> 2 & 0x7FFFF) << 5
            UINT32.pack_into(data, 4 * i, v)
    return bytes(data)


class Recorder:
    """A stream that remembers what has been read from it."""

    def __init__(self, stream):
        self.stream = stream
        self.seen = bytearray()

    def read(self, length):
        data = self.stream.read(length)
        self.seen += data
        return data

    def take(self):
        seen, self.seen = bytes(self.seen), bytearray()
        return seen


def read_exact(stream, length):
    data = stream.read(length)
    if len(data) != length:
        raise ValueError("unexpected end of stream")
    return data


def read_varint(stream):
    value = 0
    for group in range(4):
        byte = read_exact(stream, 1)[0]
        value |= (byte & 127) << 7 * group
        if byte < 128:
            if byte == 0 and group:
                break
            return value
    raise ValueError("invalid varint")


def read_plan(archive, size, transform):
    item, row = read_exact(archive, 1)[0], read_varint(archive)
    contexts = read_exact(archive, size.contexts)
    runs = read_exact(archive, size.runs)
    direct = read_exact(archive, 4)
    codes = read_exact(archive, 2 * (size.contexts + size.runs))
    known = all(number in CONTEXTS for number in contexts + runs + direct)
    if not known or not 1 <= runs[0] <= 8 or item == 0 or row > 65535:
        raise ValueError("invalid plan")
    return Plan(contexts, runs, direct, codes, item, row, transform)


def decode_payload(plan, payload, length):
    model = Model(plan)
    payload = Recorder(payload)
    while len(model.text.data) < length:
        count = min(CHUNK, length - len(model.text.data))
        words = read_varint(payload)
        if words == 0:
            model.skip(read_exact(payload, count))
            continue
        reader = Reader(payload, words - 1)
        for _ in range(count):
            model.code(reader)
        reader.finish()
    if payload.read(1):
        raise ValueError("trailing payload bytes")
    return transformed(model.text.data, plan.transform, -1)


def decode(archive, max_output=None):
    """Yield each verified frame of the archive after its signature has been read."""
    from io import BytesIO

    archive = Recorder(archive)
    kind, f = read_exact(archive, 2)
    if kind != 1 or not 16 <= f <= 24:
        raise ValueError("unsupported model parameters")
    checksum = crc32(MAGIC + archive.take())
    total = 0
    last = False
    while not last:
        flags = read_exact(archive, 1)[0]
        stored, last = flags & 1, flags >> 1 & 1
        length = read_varint(archive) if last else 1 << f
        if length > 1 << f or (length == 0 and (total or not stored)):
            raise ValueError("invalid decoded length")
        if stored:
            if flags >> 2:
                raise ValueError("invalid flags of a stored frame")
            size = length
        else:
            if flags >> 3 & 1 or flags >> 4 > ARM64:
                raise ValueError("invalid flags")
            plan = read_plan(archive, LARGE if flags >> 2 & 1 else SMALL, flags >> 4)
            size = read_varint(archive)
            if size >= length:
                raise ValueError("a coded frame must be smaller than its bytes")
        total += length
        if max_output is not None and total > max_output:
            raise ValueError("output limit exceeded")
        checksum = crc32(archive.take(), checksum)
        body = read_exact(archive, size)
        data = body if stored else decode_payload(plan, BytesIO(body), length)
        checksum = crc32(data, checksum)
        if UINT32.unpack(read_exact(archive, 4))[0] != checksum:
            raise ValueError("frame checksum mismatch")
        archive.take()
        yield data
    if archive.read(1):
        raise ValueError("trailing archive bytes")


def varint(value):
    output = bytearray()
    while value > 127:
        output.append(value & 127 | 128)
        value >>= 7
    output.append(value)
    return bytes(output)


def encode_payload(plan, data, raw_chunks):
    data = transformed(data, plan.transform, 1)
    model = Model(plan)
    payload = bytearray()
    for start in range(0, len(data), CHUNK):
        chunk = data[start:start + CHUNK]
        if start // CHUNK in raw_chunks:
            payload += b"\0" + chunk
            model.skip(chunk)
            continue
        writer = Writer()
        for writer.byte in chunk:
            model.code(writer)
        payload += writer.finish()
    return bytes(payload)


def encode(data, f, plans, raw_chunks=()):
    """Write an archive whose frames cycle through the plans, or are stored without one.

    Chunks whose number in their frame is in `raw_chunks` bypass the model. A
    frame is stored as well when coding would not make it smaller.
    """
    archive = bytearray(MAGIC + bytes([1, f]))
    checksum = crc32(archive)
    size = 1 << f
    for start in range(0, max(len(data), 1), size):
        frame = data[start:start + size]
        plan = plans[start // size % len(plans)] if plans and frame else None
        body = encode_payload(plan, frame, raw_chunks) if plan else frame
        last = start + size >= len(data)
        length = varint(len(frame)) if last else b""
        if plan is None or len(body) >= len(frame):
            head = bytes([1 | last << 1]) + length
            body = frame
        else:
            flags = last << 1 | (plan.size is LARGE) << 2 | plan.transform << 4
            head = bytes([flags]) + length + plan.head() + varint(len(body))
        checksum = crc32(frame, crc32(head, checksum))
        archive += head + body + UINT32.pack(checksum)
    return bytes(archive)
