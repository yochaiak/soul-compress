"""Version 2 archives in Python, written from docs/FORMAT.md independently of the Rust codec.

It favours plain statements of the specification over speed and handles about
a kilobyte per second. The writer takes the structure of each frame from its
caller, so it can produce frames that the Rust planner would never choose.
"""

from struct import Struct
from zlib import crc32

MAGIC = b"SOULCMP\x02"
UINT32 = Struct("<I")
MASK32 = 2**32 - 1
MASK64 = 2**64 - 1
A = 0x9E3779B97F4A7C15
B = 0xD6E8FEB86659FD93
TEXT, BINARY, RECORD = range(3)
SETS = (
    (1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17, 18),
    (1, 2, 3, 4, 6, 10, 13, 19, 20, 21, 22, 14, 12, 23, 24, 25),
    (1, 2, 3, 5, 6, 10, 13, 19, 26, 27, 28, 29, 30, 31, 32, 33),
)


def clamp(value, low, high):
    return low if value < low else high if value > high else value


def signed(value, bits):
    value &= (1 << bits) - 1
    return value - (1 << bits) if value >> (bits - 1) else value


def hashed(value, salt):
    h = ((value ^ (salt * B & MASK64)) * A) & MASK64
    return ((h ^ (h >> 32)) * B & MASK64) >> 32


def spread(value, bits):
    return (value * A & MASK64) >> (64 - bits)


def qlog(value):
    if value == 0:
        return 0
    e = value.bit_length() - 1
    return 4 * e + ((4 * value >> e) & 3)


def logistic_tables():
    e = [2**32]
    for _ in range(2815):
        e.append(e[-1] * 4278222805 >> 32)
    quotients = [2**48 // (2**32 + value) for value in e]
    # squash(x) is SQUASH[x + 2815].
    squash = [max(65536 - q, 1) for q in reversed(quotients[1:])]
    squash += [min(q, 65535) for q in quotients]
    stretch, x = [], -2815
    for i in range(4096):
        while x < 2815 and squash[x + 1 + 2815] <= 16 * i + 8:
            x += 1
        stretch.append(x)
    return squash, stretch


def history_tables():
    larger = (24, 24, 14, 10, 6, 5)

    def allowed(z, o):
        return min(z, o) <= 5 and max(z, o) <= larger[min(z, o)]

    states = sorted(
        {(z + o, z, last if z and o else int(o > 0))
         for z in range(25) for o in range(25) if allowed(z, o) for last in (0, 1)}
    )
    number = {state: index for index, state in enumerate(states)}
    following, priors, one_sided = [], [], []
    for total, z, _ in states:
        o = total - z
        row = []
        for y in (0, 1):
            same, other = (o + 1, z) if y else (z + 1, o)
            if other > 1:
                other = 1 + (other + 2) // 4
            while not allowed(same, other):
                if same >= other:
                    same -= 1
                else:
                    other -= 1
            zeros, ones = (other, same) if y else (same, other)
            last = y if zeros and ones else int(ones > 0)
            row.append(number[zeros + ones, zeros, last])
        following.append(row)
        priors.append(((100 * o + 40) << 22) // (100 * total + 80))
        one_sided.append(z == 0 or o == 0)
    return following, priors, one_sided


SQUASH, STRETCH = logistic_tables()
FOLLOWING, PRIORS, ONE_SIDED = history_tables()


def squash(x):
    return SQUASH[clamp(x, -2815, 2815) + 2815]


class Table:
    """Adaptive probabilities by key, created on first use."""

    def __init__(self, limit, start=lambda key: (2**21, 3)):
        self.limit = limit
        self.start = start
        self.cells = {}

    def cell(self, key):
        cell = self.cells.get(key)
        if cell is None:
            cell = self.cells[key] = list(self.start(key))
        return cell

    def learn(self, key, bit):
        cell = self.cell(key)
        p, n = cell
        cell[0] = p + (((2**22 - 1) * bit - p) * (131072 // (2 * n + 3)) >> 16)
        if n < self.limit:
            cell[1] = n + 1


def logit(cell):
    return STRETCH[cell[0] >> 10]


class Refinement:
    def __init__(self):
        self.table = Table(127, lambda key: (64 * squash(256 * key[1] - 2816), 6))
        self.used = None

    def refine(self, x, row):
        j, k = divmod(x + 2816, 256)
        self.used = (row, j + (k >> 7))
        below, above = self.table.cell((row, j))[0], self.table.cell((row, j + 1))[0]
        return (below * (256 - k) + above * k) >> 14

    def learn(self, bit):
        self.table.learn(self.used, bit)


class History:
    """The decoded bytes and the text state."""

    def __init__(self, m):
        self.size = 64 << m
        self.ring = bytearray(self.size)
        self.position = 0
        self.recent = 0
        self.after1 = [0] * 256
        self.after2 = {}
        self.classes = 0
        self.words = (0, 0, 0)
        self.marks = 0
        self.line = self.previous = 0
        self.start = 0
        self.above = {}
        self.fields = {}
        self.begin_field(0)

    def __getitem__(self, position):
        return self.ring[position % self.size]

    def back(self, distance):
        if distance == 0 or distance > self.position:
            return 0
        return self[self.position - distance]

    def begin_field(self, number):
        self.field = number
        self.prefix = 0
        self.origin = self.position
        if number < 64:
            self.fields[number] = self.position

    def append(self, c):
        one, two = self.recent & 0xFF, self.recent & 0xFFFF
        self.after1[one] = (self.after1[one] << 8 | c) & MASK32
        self.after2[two] = (self.after2.get(two, 0) << 8 | c) & MASK32
        self.ring[self.position % self.size] = c
        self.position += 1
        self.recent = (self.recent << 8 | c) & MASK64
        self.classes = (self.classes << 3 | character_class(c)) & MASK32

        letter = 65 <= c <= 90 or 97 <= c <= 122
        if letter or c >= 128:
            lower = c + 32 if 65 <= c <= 90 else c
            self.words = (extend(self.words[0], lower), *self.words[1:])
        elif self.words[0]:
            self.words = (0, *self.words[:2])
        if c < 128 and not letter and not 48 <= c <= 57:
            self.marks = (self.marks << 8 | c) & MASK32

        if c == 10:
            self.previous, self.line = self.line, self.position
            self.start = 0
            self.above, self.fields = self.fields, {}
            self.begin_field(0)
            return
        if self.position - self.line <= 4:
            self.start = (self.start << 8 | c) & 0xFFFF
        if c in b",;\t|":
            self.begin_field(self.field + 1)
        else:
            self.prefix = extend(self.prefix, c)

    def before_line(self, position):
        return self[position] if position < self.line else 0

    def context(self, number, item, row, match):
        """Value of a context, following the table in the specification."""
        r = self.recent
        r1, r2, r3 = r & 255, r >> 8 & 255, r >> 16 & 255
        p = self.position
        word1, word2, word3 = self.words
        if number <= 6:
            return r & (1 << 8 * (1, 2, 3, 4, 6, 8)[number - 1]) - 1
        if number == 7:
            return word1 or r & 0xFFFF | 1 << 40
        if number == 8:
            return word1 << 32 | word2
        if number == 9:
            return word1 << 32 | word3
        if number == 10:
            return self.after1[r1] & 0xFFFFFF
        if number == 11:
            return (self.after2.get(r & 0xFFFF, 0) & 0xFFFF) << 16 | r1
        if number == 12:
            return self.after2.get(r & 0xFFFF, 0) & 0xFFFFFF
        if number == 13:
            return r1 | match.expected << 8 | min(match.length, 15) << 24
        if number == 14:
            return self.classes & 0xFFFFFF
        if number == 15:
            up = self.before_line(self.previous + p - self.line)
            return min(p - self.line, 255) | up << 8
        if number == 16:
            return self.marks | word1 << 32
        if number == 17:
            return self.prefix | self.field << 32
        if number == 18:
            a = b = 0
            if min(self.field, 63) in self.above:
                q = self.above[min(self.field, 63)] + p - self.origin
                a, b = self.before_line(q), self.before_line(q + 1)
            return a | b << 8 | r1 << 16
        if number in (19, 20, 25, 26):
            masks = {19: 0xF0F0F0F0, 20: 0xFF00FF00, 25: 0xFFFF0000FFFF, 26: 0x00FFFF00}
            return r & masks[number]
        if number == 21:
            return r >> 16 & 0xFFFF
        if number == 22:
            return r2
        if number == 23:
            return p & 15 | r1 << 8
        if number == 24:
            return self.start | r1 << 16
        if number == 27:
            return p % item | (r & 0xFFFF) << 8
        if number == 28:
            return r3
        north, west = self.back(row), self.back(item)
        northwest = self.back(row + item) if row else 0
        column = p % row if row else 0
        if number == 29:
            plane = (north + west - northwest) & 255
            return plane | ((west - northwest) & 0xF8) << 8 | p % item << 16
        if number == 30:
            return north | column << 8
        if number == 31:
            return north | (self.back(row - 1) if row else 0) << 8 | r1 << 16
        if number == 32:
            return north | self.back(2 * row) << 8 | p % item << 16
        assert number == 33
        return column | r1 << 16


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


def extend(h, c):
    h = (h + c + 1) * 0x2F0B4C47 & MASK32
    return (h << 11 | h >> 21) & MASK32


class Match:
    def __init__(self, minimum, m):
        self.minimum = minimum
        self.bits = m + 2
        self.index = {}
        self.source = self.length = self.misses = self.expected = 0
        self.confidence = Table(1023, lambda key: (3 * 2**20, 3))
        self.used = self.predicted = None

    def predict(self, partial, t):
        self.used = None
        expected = self.expected | 256
        if self.source == 0 or expected >> (8 - t) != partial:
            return 0, 0
        n = min(self.length, 63)
        b = n if n < 16 else 12 + n // 4
        self.used = b + 32 * (self.misses % 8)
        self.predicted = expected >> (7 - t) & 1
        x = logit(self.confidence.cell(self.used))
        return (x if self.predicted else -x), 1 + b // 6

    def learn(self, bit):
        if self.used is not None:
            self.confidence.learn(self.used, int(self.predicted == bit))

    def advance(self, history, c):
        p = history.position
        if self.source:
            hit = c == self.expected
            self.length = min(self.length + 1, 65535) if hit and self.length else 0
            self.misses = (2 * self.misses + (not hit)) % 256
            self.source += 1
            if self.misses == 255:
                self.source = 0
        entry = spread(history.recent << (64 - 8 * self.minimum) & MASK64, self.bits)
        candidate = self.index.get(entry, 0)
        self.index[entry] = p & MASK32
        if self.length == 0 and candidate:
            d = (p - candidate) & MASK32
            q = p - d
            if 1 <= d < history.size:
                count = 0
                while count < min(400, q) and history[q - count - 1] == history[p - count - 1]:
                    count += 1
                if count >= 4:
                    self.length, self.source, self.misses = count, q, 0
        self.expected = history[self.source] if self.source else 0


class Numeric:
    def __init__(self):
        self.structure = None
        self.tables = [Table(1000) for _ in range(3)]

    def begin(self, structure, history):
        if structure != self.structure:
            self.structure = structure
            row = structure[1]
            self.weights = [[49152 if row and j == 8 else 0 for j in range(16)]
                            for _ in range(32)]
            self.errors = [[4096] * 3 for _ in range(32)]
        self.sample = []
        self.predict(history)

    def value(self, data):
        return int.from_bytes(data, "big" if self.structure[3] else "little")

    def predict(self, history):
        item, row, w, _ = self.structure
        width = 1 << w
        n, scale = 8 * width, max(8 * width - 24, 0)
        p = history.position
        self.channel = p % item // width

        def sample(d):
            if d > p:
                return 0
            return self.value(bytes(history[p - d + i] for i in range(width)))

        def change(a, b):
            return signed(a - b, n) >> scale

        f = [change(sample((j + 1) * item), sample((j + 2) * item)) for j in range(8)] + [0] * 8
        left = sample(item)
        if row:
            up = sample(row)
            f[8] = change(up, sample(row + item))
            f[9] = change(up, left)
            f[10] = change(sample(row - item) if row > item else 0, up)
            f[11] = change(up, sample(2 * row))
            planar = left + up - sample(row + item)
        else:
            planar = 2 * left - sample(2 * item)
        for j, d in ((12, width), (14, 2 * width)):
            if item > d:
                f[j] = change(sample(d), sample(d + item))
                if row:
                    f[j + 1] = change(sample(d), sample(d + row))
        weighted = sum(x * a for x, a in zip(f, self.weights[self.channel]))
        self.features = f
        self.predictions = (left + ((weighted + 32768 >> 16) << scale), planar, left)
        self.spreads = [qlog(e) for e in self.errors[self.channel]]

    def inputs(self, partial, t):
        _, _, w, big = self.structure
        n, o = 8 << w, len(self.sample)
        h = n - 8 - 8 * o if big else 8 * o
        known = self.value(bytes(self.sample) + bytes((1 << w) - o))
        middle = known + (((2 * partial + 1) << (7 - t) & 255) << h)
        self.used, sharpness = [], None
        for q, spread_ in zip(self.predictions, self.spreads):
            delta = signed(q - middle, n if big else h + 8)
            near = clamp(qlog(256 * abs(delta)) - spread_ + 14, 0, 31)
            wide = clamp(4 * (15 - t + h) - spread_ + 16 >> 1, 0, 15)
            self.used.append(16384 * (delta < 0) + 512 * near + 32 * wide + 8 * o + t)
            if sharpness is None:
                sharpness = wide
        return [logit(table.cell(key)) for table, key in zip(self.tables, self.used)], sharpness

    def learn(self, bit):
        for table, key in zip(self.tables, self.used):
            table.learn(key, bit)

    def advance(self, history, c):
        self.sample.append(c)
        width = 1 << self.structure[2]
        if len(self.sample) < width:
            return
        s, self.sample = self.value(bytes(self.sample)), []
        n, scale = 8 * width, max(8 * width - 24, 0)
        errors = self.errors[self.channel]
        for k, q in enumerate(self.predictions):
            errors[k] += 256 * abs(signed(s - q, n)) - errors[k] >> 3
        miss = signed(s - self.predictions[0], n) >> scale
        g = (abs(miss) << 28) // (256 + sum(x * x for x in self.features))
        if miss < 0:
            g = -g
        weights = self.weights[self.channel]
        for j, x in enumerate(self.features):
            weights[j] = clamp(weights[j] + (x * g + 65536 >> 17), -(2**20), 2**20)
        self.predict(history)


class ContextSet:
    """Statistics and weights that each context set keeps for itself."""

    def __init__(self, kind):
        self.fast = Table(255, lambda key: (PRIORS[key[1]], 3))
        self.slow = Table(1000, lambda key: (PRIORS[key[2]], 3))
        self.initial = [65536] * 16 + [0] * 16 + [32768] * 16 + [0] * 16
        self.initial += [65536, 0, 32768, 196608, 65536, 0]
        self.initial += [196608, 98304, 65536] if kind == RECORD else [0, 0, 0]
        self.vectors = {}
        self.final = [[209715] * 5 for _ in range(256)]

    def vector(self, key):
        if key not in self.vectors:
            self.vectors[key] = list(self.initial)
        return self.vectors[key]


class Model:
    def __init__(self, m):
        self.buckets = 5 << m
        self.slots = {}
        self.history = History(m)
        self.long, self.short = Match(8, m), Match(4, m)
        self.numeric = Numeric()
        self.order0, self.order1, self.order2 = Table(255), Table(255), Table(255)
        self.refinements = [Refinement() for _ in range(3)]
        self.sets = [None, None, None]

    def begin(self, kind, item, row, w, big):
        self.kind, self.item, self.row = kind, item, row
        if self.sets[kind] is None:
            self.sets[kind] = ContextSet(kind)
        if kind == RECORD:
            self.numeric.begin((item, row, w, big), self.history)

    def load(self, keys):
        places, copies = [], []
        for key in keys:
            number = key * self.buckets >> 32
            bucket = self.slots.setdefault(number, [bytearray(16) for _ in range(4)])
            check = spread(key, 8)
            slot = next((i for i in range(4) if bucket[i][0] == check), None)
            if slot is None:
                slot = min(range(4), key=lambda i: bucket[i][1])
                bucket[slot] = bytearray([check]) + bytearray(15)
            places.append((bucket, slot))
            copies.append(bytearray(bucket[slot]))
        return places, copies

    def code(self, coder):
        """Predict and learn one byte. `coder` turns each probability into a bit."""
        history = self.history
        statistics = self.sets[self.kind]
        r1, r2, pair = history.recent & 255, history.recent >> 8 & 255, history.recent & 0xFFFF
        rate = 1400 + 24576000 // (4096 + history.position)
        keys = [hashed(history.context(number, self.item, self.row, self.long), number)
                for number in SETS[self.kind]]
        partial = 1
        for t in range(8):
            if t % 4 == 0:
                if t == 4:
                    keys = [hashed(key, 64 + partial) for key in keys]
                places, copies = self.load(keys)
                group = hashed(partial | pair << 8, 98) % 2**14
                node = 1

            # Prediction.
            states = [copy[node] for copy in copies]
            x = [0] * 73
            for i, s in enumerate(states):
                if s:
                    fast = statistics.fast.cell((i, s))
                    x[i] = logit(fast)
                    x[16 + i] = (fast[0] >> 6) - 32768 >> 6
                    x[32 + i] = x[i] if ONE_SIDED[s] else 0
                    x[48 + i] = logit(statistics.slow.cell((t, i, s)))
            x[64] = logit(self.order0.cell(partial))
            x[65] = logit(self.order1.cell((r1, partial)))
            x[66] = logit(self.order2.cell((group, node)))
            x[67], level = self.long.predict(partial, t)
            x[68], _ = self.short.predict(partial, t)
            x[69] = 256
            detail = history.classes & 4095
            if self.kind == RECORD:
                x[70:73], sharpness = self.numeric.inputs(partial, t)
                detail = 8 * sharpness + t
            known = sum(s != 0 for s in states[:5])
            selectors = (partial, r1, 64 * known + 8 * level + t, 256 * known + r2, detail)
            vectors = [statistics.vector(key) for key in enumerate(selectors)]
            active = [(j, value) for j, value in enumerate(x) if value]
            y = [clamp(sum(value * (v[j] >> 4) >> 8 for j, value in active) >> 8, -2815, 2815)
                 for v in vectors]
            final = statistics.final[partial]
            z = clamp(sum(a * b for a, b in zip(y, final)) >> 20, -2815, 2815)
            rows = (partial, (r1, partial), hashed(partial | pair << 8, 99) >> 16)
            total = squash(z) + sum(f.refine(z, row) for f, row in zip(self.refinements, rows))
            bit = coder(clamp(total + 2 >> 2, 1, 65535))

            # Learning.
            for i, s in enumerate(states):
                statistics.fast.learn((i, s), bit)
                statistics.slow.learn((t, i, s), bit)
                copies[i][node] = FOLLOWING[s][bit]
            self.order0.learn(partial, bit)
            self.order1.learn((r1, partial), bit)
            self.order2.learn((group, node), bit)
            self.long.learn(bit)
            self.short.learn(bit)
            if self.kind == RECORD:
                self.numeric.learn(bit)
            for refinement in self.refinements:
                refinement.learn(bit)
            e = (65536 * bit - squash(z)) * 600 >> 10
            for k in range(5):
                final[k] = clamp(final[k] + (y[k] * e + 8192 >> 14), -(2**23), 2**23)
            energy = sum(value * value >> 10 for _, value in active)
            g = min(rate * 80000 // (20000 + energy), 8000)
            for v, value in zip(vectors, y):
                e = (65536 * bit - squash(value)) * g >> 10
                for j, value in active:
                    v[j] = clamp(v[j] + (value * e + 8192 >> 14), -(2**23), 2**23)

            partial = 2 * partial + bit
            node = 2 * node + bit
            if t % 4 == 3:
                for (bucket, slot), copy in zip(places, copies):
                    bucket[slot] = copy

        c = partial - 256
        history.append(c)
        if self.kind == RECORD:
            self.numeric.advance(history, c)
        self.long.advance(history, c)
        self.short.advance(history, c)
        return c


class Interval:
    def __init__(self):
        self.low, self.high = 0, MASK64

    def split(self, p):
        return self.low + ((self.high - self.low) * p >> 16)

    def narrow(self, bit, split):
        """Keep the half of a bit and return the bytes that both ends now share."""
        if bit:
            self.high = split
        else:
            self.low = split + 1
        settled = bytearray()
        while self.low >> 56 == self.high >> 56:
            settled.append(self.high >> 56)
            self.low = self.low << 8 & MASK64
            self.high = (self.high << 8 | 255) & MASK64
        return settled

    def tail(self):
        if self.low == 0:
            return b""
        high = self.high.to_bytes(8, "big")
        return next(high[:k] for k in range(1, 9)
                    if int.from_bytes(high[:k].ljust(8, b"\0"), "big") >= self.low)


class PayloadReader:
    def __init__(self, payload):
        self.payload = payload
        self.interval = Interval()
        self.settled = 0

    def bit(self, p):
        window = self.payload[self.settled:self.settled + 8].ljust(8, b"\0")
        split = self.interval.split(p)
        bit = int(int.from_bytes(window, "big") <= split)
        self.settled += len(self.interval.narrow(bit, split))
        return bit

    def finish(self):
        settled = self.settled
        if settled > len(self.payload) or self.payload[settled:] != self.interval.tail():
            raise ValueError("the payload is not the writer's")


class PayloadWriter:
    def __init__(self):
        self.payload = bytearray()
        self.interval = Interval()

    def code(self, model, byte):
        bits = bits_of(byte)

        def coder(p):
            bit = next(bits)
            self.payload += self.interval.narrow(bit, self.interval.split(p))
            return bit

        model.code(coder)

    def finish(self):
        return bytes(self.payload + self.interval.tail())


def bits_of(byte):
    return iter([byte >> shift & 1 for shift in range(7, -1, -1)])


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
    for group in range(3):
        byte = read_exact(stream, 1)[0]
        value |= (byte & 127) << 7 * group
        if byte < 128:
            if byte == 0 and group:
                break
            return value
    raise ValueError("invalid varint")


def decode(archive, max_output=None):
    """Yield each verified frame of the archive after its signature has been read."""
    archive = Recorder(archive)
    kind, m, f = read_exact(archive, 3)
    if kind != 1 or not 8 <= m <= 19 or not 8 <= f <= 20:
        raise ValueError("unsupported model parameters")
    model = None
    checksum = crc32(MAGIC + archive.take())
    total = 0
    last = False
    while not last:
        flags = read_exact(archive, 1)[0]
        kind, stored, last = flags & 3, flags >> 2 & 1, flags >> 3 & 1
        w, big = flags >> 4 & 3, flags >> 6 & 1
        length = read_varint(archive) if last else 1 << f
        item, row = (read_exact(archive, 1)[0], read_varint(archive)) if kind == RECORD else (1, 0)
        if (flags >> 7 or kind == 3 or w == 3 or length > 1 << f
                or (length == 0 and (total or flags != 0x0C))
                or not 1 <= item <= 32 or item % (1 << w) or row > 65535
                or (big and not w) or (kind != RECORD and w)):
            raise ValueError("invalid frame")
        size = length if stored else read_varint(archive)
        if not stored and size >= length:
            raise ValueError("a coded frame must be smaller than its bytes")
        total += length
        if max_output is not None and total > max_output:
            raise ValueError("output limit exceeded")
        checksum = crc32(archive.take(), checksum)
        body = read_exact(archive, size)
        if model is None:
            model = Model(m)
        model.begin(kind, item, row, w, big)
        if stored:
            for byte in body:
                bits = bits_of(byte)
                model.code(lambda p: next(bits))
            data = body
        else:
            reader = PayloadReader(body)
            data = bytes(model.code(reader.bit) for _ in range(length))
            reader.finish()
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


def encode(data, m, f, structures):
    """Write an archive whose frames cycle through (set, item, row, w, big) structures.

    A frame is stored when coding would not make it smaller.
    """
    archive = bytearray(MAGIC + bytes([1, m, f]))
    checksum = crc32(archive)
    model = Model(m)
    size = 1 << f
    for start in range(0, max(len(data), 1), size):
        frame = data[start:start + size]
        structure = structures[start // size % len(structures)] if frame else (TEXT, 1, 0, 0, 0)
        kind, item, row, w, big = structure
        model.begin(*structure)
        writer = PayloadWriter()
        for byte in frame:
            writer.code(model, byte)
        payload = writer.finish()
        stored = len(payload) >= len(frame)
        last = start + size >= len(data)
        head = bytes([kind | stored << 2 | last << 3 | w << 4 | big << 6])
        if last:
            head += varint(len(frame))
        if kind == RECORD:
            head += bytes([item]) + varint(row)
        if not stored:
            head += varint(len(payload))
        checksum = crc32(frame, crc32(head, checksum))
        archive += head + (frame if stored else payload) + UINT32.pack(checksum)
    return bytes(archive)
