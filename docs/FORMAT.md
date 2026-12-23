# SOUL Compress archive format version 1

The eighth byte of an archive is its format version. [Version 2](#soul-compress-archive-format-version-2)
is specified below.

A version 1 archive stores one byte stream. It begins with the eight bytes
`53 4f 55 4c 43 4d 50 01`, then zero or more blocks and an end marker. Integers
are little-endian. Writers fill 65,536-byte blocks except for the final block,
which may be shorter. The empty stream has no blocks.

| Data block field | Bytes | Contents |
| --- | ---: | --- |
| Decoded length | 4 | Unsigned integer from 1 through 65,536 |
| Representation | 1 | 0 for literal, 1 for Scope |
| Payload | Variable | Length is determined by the representation and decoded length |
| Block checksum | 4 | CRC-32 of the reconstructed block |

The end marker is a four-byte decoded length of zero, followed by the
four-byte CRC-32 of all reconstructed bytes in order. EOF must immediately
follow this checksum. The checksum algorithm is the IEEE CRC-32 used by
zlib, with CRC-32 of an empty stream equal to zero.

An empty valid archive is therefore:

```text
53 4f 55 4c 43 4d 50 01 00 00 00 00 00 00 00 00
```

## Representation 0

The literal payload is the block's exact bytes, so its length equals the
decoded length. The format can carry arbitrary byte sequences.

## Representation 1

A Scope block consists of 16-byte records. Each record contains the first
and second resident coordinate numerators in that order, as two signed
64-bit integers. The block's decoded length must be a multiple of 16.

The payload packs one bit per record, least-significant bit first in each
byte. Bit 0 means a negative observation. Bit 1 means a positive
observation. The payload is rounded up to a whole byte and any unused bits
at the end must be zero.

For each block, start with a default `Scope` channel from SOUL Engine 0.3.1.
Apply each observation using `Scope::push`. After each push serialize
`readout().first()` and `readout().second()` for that record. Reset the channel
before records 0, 16, 32 and every following multiple of 16, counting from
zero within the block. The coordinate scale is fixed by this Engine release.
The stream stores neither floating-point values nor per-block parameters.

The writer tries both observations as needed at each record and chooses
Scope if the full input block replays exactly and the packed block occupies
fewer bytes than a literal block. The same block framing applies to either
representation. Reported archive sizes include the header, checksums and
end marker.

## Reader requirements

Reject unknown versions and representations, oversized blocks, a block after
a short block, incorrect Scope lengths and nonzero padding, mismatched
checksums, truncation, and bytes after the footer. Enforce the caller's
decoded-byte limit before reconstructing any part of the next block. A
restore to a file can stage the output and publish it after verifying EOF.

The stream has no original path, pathname metadata, external model,
or trained parameters. A decoder needs only the archive and the documented
version of the Scope transition. It can operate with one decoded block and
512 bytes of packed Scope observations.

# SOUL Compress archive format version 2

A version 2 archive stores one byte stream as a sequence of frames. An
arithmetic coder writes each frame with probabilities from a model that learns
from every byte. The decoder makes the same predictions and the same updates,
so the archive carries no trained parameters. The model starts from the fixed
state given here and continues from one frame to the next.

The model combines published ideas: context modelling (Cleary and Witten,
1984), arithmetic coding (Witten, Neal and Cleary, 1987), logistic mixing,
bit histories and secondary estimation (Mahoney, 2005), least-mean-squares
adaptation (Widrow and Hoff, 1960) and planar prediction (Weinberger, Seroussi
and Sapiro, 2000). SOUL Engine takes no part in this representation.

## Notation

All arithmetic is on integers. `>>` rounds toward minus infinity, `/` divides
nonnegative numbers and drops the remainder, and `mod` is never negative.
`&`, `|`, `^` and `<<` act on bits. Shifts bind tighter than `&`, `^` and `|`,
and products and sums bind tighter than shifts. `clamp(x, a, b)` limits `x` to
`a..b`, and `[condition]` is 1 when the condition holds and 0 otherwise.
`signed(x, n)` is the integer in `-2^(n-1)..2^(n-1)-1` that equals `x` modulo
`2^n`. Sizes and positions are in bytes.

`P` is the number of bytes decoded so far, `r1` is the last of them, `r2` the
one before it and so on; bytes before the beginning are zero. `R` holds the
last eight: `R = r1 | r2 << 8 | ... | r8 << 56`.

## Framing

| Header field | Bytes | Contents |
| --- | ---: | --- |
| Signature | 8 | `53 4f 55 4c 43 4d 50 02` |
| Model | 1 | 1, the model specified here |
| Memory exponent `m` | 1 | 8 through 19 |
| Frame exponent `f` | 1 | 8 through 20 |

At least one frame follows.

| Frame field | Bytes | Present in | Contents |
| --- | ---: | --- | --- |
| Flags | 1 | All frames | See below |
| Decoded length | 1 to 3 | The last frame | Varint, 1 through `2^f` |
| Item | 1 | Record frames | 1 through 32 |
| Row | 1 to 3 | Record frames | Varint, 0 through 65,535 |
| Payload length | 1 to 3 | Coded frames | Varint, less than the decoded length |
| Body | Variable | All frames | The payload, or the bytes of a stored frame |
| Checksum | 4 | All frames | CRC-32 of the header, and of the head and the decoded bytes of each frame so far |

| Flag bits | Meaning |
| --- | --- |
| 0 and 1 | Context set: 0 text, 1 binary, 2 record. 3 is invalid |
| 2 | The frame is stored |
| 3 | The frame is the last one |
| 4 and 5 | `w`: samples have `2^w` bytes, where `w` is 0, 1 or 2 |
| 6 | Samples are big-endian |
| 7 | Zero |

Every frame except the last decodes to exactly `2^f` bytes. EOF must follow the
last checksum. An empty stream has one frame with flags `0c` and decoded length
zero; no other frame may be empty.

The head of a frame is everything before its body. The checksum continues over
the 11 header bytes, the head and the decoded bytes of the first frame, those
of the second and so on, in this order, so it covers every byte of an archive
that a decoder interprets.

The item of a record frame must be a multiple of `2^w`, and flag bit 6 requires
`w > 0`. In other frames bits 4 through 6 are zero, the item is 1 and the row
is 0. The writer may choose any valid context set and record structure; they
affect only the size.

A varint holds groups of seven bits, least significant first. Bit 7 is set in
every byte but the last, and the last byte of a longer varint is not zero.

## Arithmetic coder

Each byte is coded from its most significant bit down. The model gives the
probability `p` of a one in units of 1/65,536, from 1 through 65,535. A coded
frame starts with `low = 0` and `high = 2^64 - 1`. For each bit:

1. `split = low + ((high - low) * p >> 16)`.
2. A one sets `high = split`. A zero sets `low = split + 1`.
3. While the most significant bytes of `low` and `high` are equal, that byte
   enters the payload, `low = low << 8` and `high = high << 8 | 255`, both
   modulo `2^64`.

After the last bit, nothing follows if `low = 0`. Otherwise the writer appends
the first `k` bytes of `high`, most significant first, for the smallest `k`
whose bytes followed by zeros give at least `low`.

A reader keeps the next eight payload bytes as a big-endian integer, with zeros
beyond the end. A bit is one if that integer is at most `split`. The payload
must be exactly the one that a writer produces for the decoded bits.

A stored frame bypasses the coder, but its bytes pass through the model with
the same predictions and updates.

## Fixed functions

**Logistic functions.** Let `e(0) = 2^32` and
`e(k) = e(k-1) * 4278222805 >> 32`. For `0 <= x <= 2815` let
`q = 2^48 / (2^32 + e(x))`. Then `squash(x) = min(q, 65535)` and
`squash(-x) = max(65536 - q, 1)`. Arguments beyond 2,815 in magnitude are first
clamped. For `0 <= i <= 4095`, `stretch(i)` is the largest `x` in
`-2815..2815` with `squash(x) <= 16 * i + 8`, or -2815 if there is none.

**Adaptive probabilities.** An adaptive probability is a pair `(p, n)` with
`0 <= p < 2^22` and `n <= 1023`. Unless stated otherwise it starts as
`(2^21, 3)`. Its logit is `stretch(p >> 10)`. Learning a bit `y` with a limit
sets `p = p + (((2^22 - 1) * y - p) * (131072 / (2 * n + 3)) >> 16)` and then
increases `n` by one if it is below the limit.

**Bit histories.** A history is a number of zeros `z`, a number of ones `o` and
the last bit. It is allowed if the smaller count is at most 5 and the larger
one is at most 24, 24, 14, 10, 6 or 5 for a smaller count of 0 through 5. If
either count is zero, the last bit is `[o > 0]`. The 235 allowed histories are
numbered from zero in the order of `z + o`, then `z`, then the last bit.

To add a bit `y`, increase the count of `y`. If the other count `c` is above 1,
replace it by `1 + (c + 2) / 4`. While the pair is not allowed, reduce the
count of `y` by one if it is at least the other count, and otherwise reduce the
other count. The last bit becomes `y`, except where a zero count determines it.

The prior of a history is the adaptive probability
`(((100 * o + 40) << 22) / (100 * (z + o) + 80), 3)`. A history is one-sided if
`z = 0` or `o = 0`.

**Hashes.** With `A = 0x9e3779b97f4a7c15` and `B = 0xd6e8feb86659fd93` and all
operations modulo `2^64`, let `h = (v ^ s * B) * A`. Then
`hash(v, s) = (h ^ h >> 32) * B >> 32`, and `spread(v, n) = v * A >> 64 - n`.

**Quarter logarithm.** `qlog(0) = 0`. Otherwise `e` is the position of the
highest one bit in `v`, and `qlog(v) = 4 * e + (4 * v >> e & 3)`.

**Refinement.** A refinement has rows of 23 adaptive probabilities. Entry `j`
of each row starts as `(64 * squash(256 * j - 2816), 6)`. For a logit `x` and a
row, let `a = x + 2816`, `j = a >> 8` and `k = a & 255`. The refined
probability is `p(j) * (256 - k) + p(j+1) * k >> 14`. The coded bit is then
learned by entry `j + (k >> 7)` with limit 127.

## History and text state

The history holds the last `64 * 2^m` bytes, initially zero. `H[q]` is the
latest byte whose position is congruent to `q` modulo that size. `back(d)` is
`H[P - d]`, or zero if `d = 0` or `d > P`.

The following state is initially zero. Appending a byte `c` updates it in the
listed order, and `P` already counts `c`.

1. `after1[r]` holds the last four bytes that followed the byte `r`, and
   `after2[r | s << 8]` those that followed `s` and then `r`. For the bytes
   before `c`, each becomes `(old << 8 | c) mod 2^32`.
2. `classes = (classes << 3 | class(c)) mod 2^32`. The class is 1 for `a-z`,
   2 for `A-Z`, 3 for `0-9`, 4 for space and tab, 5 for LF and CR, 6 for other
   bytes below 32, 7 for bytes from 128, and 0 for the rest.
3. If `c` is an ASCII letter or at least 128, `word1 = extend(word1, c)` with
   `A-Z` first mapped to `a-z`. Otherwise, if `word1` is not zero, `word3`,
   `word2` and `word1` become `word2`, `word1` and zero. Here
   `extend(h, c)` is `(h + c + 1) * 0x2f0b4c47 mod 2^32`, rotated left by 11
   bits as a 32-bit integer.
4. If `c` is below 128 and neither a letter nor a digit,
   `marks = (marks << 8 | c) mod 2^32`.
5. `line` and `previous` are the positions where the current and the previous
   line begin. After an LF, `previous = line`, `line = P`, `start = 0`, the
   list `above` becomes the list `fields`, `fields` becomes empty, and field 0
   begins.
6. After any other byte, `start = (start << 8 | c) mod 2^16` if
   `P - line <= 4`. A comma, semicolon, tab or `|` begins field `field + 1`.
   Other bytes set `prefix = extend(prefix, c)`.

Beginning field `k` sets `field = k`, `prefix = 0` and `origin = P`, and records
`fields[k] = P` if `k < 64`. Field 0 begins at position 0 of the stream.

## Contexts

Each context set has sixteen contexts, listed by number.

| Set | Contexts 0 through 15 |
| --- | --- |
| Text | 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17, 18 |
| Binary | 1, 2, 3, 4, 6, 10, 13, 19, 20, 21, 22, 14, 12, 23, 24, 25 |
| Record | 1, 2, 3, 5, 6, 10, 13, 19, 26, 27, 28, 29, 30, 31, 32, 33 |

| Number | Value |
| ---: | --- |
| 1 | `r1` |
| 2 | `R & 0xffff` |
| 3 | `R & 0xffffff` |
| 4 | `R & 0xffffffff` |
| 5 | `R & 0xffffffffffff` |
| 6 | `R` |
| 7 | `word1`, or `R & 0xffff \| 2^40` if it is zero |
| 8 | `word1 << 32 \| word2` |
| 9 | `word1 << 32 \| word3` |
| 10 | `after1[r1] & 0xffffff` |
| 11 | `(after2[r1 \| r2 << 8] & 0xffff) << 16 \| r1` |
| 12 | `after2[r1 \| r2 << 8] & 0xffffff` |
| 13 | `r1 \| expected << 8 \| min(length, 15) << 24`, from the long match |
| 14 | `classes & 0xffffff` |
| 15 | `min(P - line, 255) \| up << 8`, where `up = H[previous + P - line]` if that position is before `line`, else 0 |
| 16 | `marks \| word1 << 32` |
| 17 | `prefix \| field << 32` |
| 18 | `a \| b << 8 \| r1 << 16`, defined below |
| 19 | `R & 0xf0f0f0f0` |
| 20 | `R & 0xff00ff00` |
| 21 | `R >> 16 & 0xffff` |
| 22 | `r2` |
| 23 | `P & 15 \| r1 << 8` |
| 24 | `start \| r1 << 16` |
| 25 | `R & 0xffff0000ffff` |
| 26 | `R & 0x00ffff00` |
| 27 | `P mod item \| (R & 0xffff) << 8` |
| 28 | `r3` |
| 29 | `(N + W - NW) & 255 \| ((W - NW) & 0xf8) << 8 \| (P mod item) << 16` |
| 30 | `N \| column << 8` |
| 31 | `N \| back(row - 1) << 8 \| r1 << 16` |
| 32 | `N \| back(2 * row) << 8 \| (P mod item) << 16` |
| 33 | `column \| r1 << 16` |

For context 18, let `q = above[min(field, 63)] + P - origin`. Then `a = H[q]` if
`q < line` and `b = H[q + 1]` if `q + 1 < line`. Each is zero otherwise, and
both are zero if the list has no such field.

In contexts 29 through 33, `N = back(row)`, `W = back(item)`,
`NW = back(row + item)` and `column = P mod row`. If the row is zero, `N`, `NW`,
`back(row - 1)` and `column` are zero.

## Bit-history table

The table has `5 * 2^m` buckets of four slots. A slot has a check byte and
histories 1 through 15, all initially zero.

The high and the low four bits of a byte use separate slots. A context's key is
`hash(value, number)` for the high bits, and `hash(key, 64 + 16 + high)` for the
low bits, where `high` is the value of the high four bits.

Before the first bit of each half, contexts 0 through 15 load their slots in
this order. The bucket is `key * (5 * 2^m) >> 32` and the check byte is
`spread(key, 8)`. The context takes the first slot of the bucket with that check
byte. If there is none, it takes the slot with the smallest history 1, the first
one of equals; that slot is set to zero and receives the check byte. The context
then works on a copy of the slot. After the last bit of the half, the copies are
written back to their slots in the order of the contexts.

## Prediction

For each bit, `t` is the number of bits of this byte already known, `partial` is
a one followed by these bits, and `node` is a one followed by the known bits of
the current half. `s(i)` is history `node` in the copy of context `i`.

The model forms 73 inputs `x`. The adaptive probabilities `fast(i, s)`,
`slow(t, i, s)` for each history number `s` start as that history's prior.

| Input | Value |
| --- | --- |
| `x(i)`, `i < 16` | Logit of `fast(i, s(i))` |
| `x(16 + i)` | `(p >> 6) - 32768 >> 6`, where `p` belongs to `fast(i, s(i))` |
| `x(32 + i)` | `x(i)` if `s(i)` is one-sided, else 0 |
| `x(48 + i)` | Logit of `slow(t, i, s(i))` |
| `x(64)` | Logit of `order0(partial)` |
| `x(65)` | Logit of `order1(r1, partial)` |
| `x(66)` | Logit of `order2(g, node)` with `g = hash(half \| (R & 0xffff) << 8, 98) mod 2^14`, where `half` is the value of `partial` at the beginning of the current half |
| `x(67)`, `x(68)` | Logits from the long and the short match |
| `x(69)` | 256 |
| `x(70)` to `x(72)` | Logits from the numeric predictions of a record frame, else 0 |

All four inputs of context `i` are zero if `s(i) = 0`. Let `known` be the number
of nonzero histories among `s(0)` through `s(4)`.

Five weight vectors are chosen by these selectors:

1. `partial`
2. `r1`
3. `64 * known + 8 * level + t`, with the confidence level of the long match
4. `256 * known + r2`
5. `8 * sharpness + t` in a record frame, else `classes & 4095`

Every weight vector starts with 65,536 for `x(0)` to `x(15)`, `x(64)` and
`x(68)`, 32,768 for `x(32)` to `x(47)` and `x(66)`, 196,608 for `x(67)`, and
zero elsewhere. The vectors of the record set start with 196,608, 98,304 and
65,536 for `x(70)`, `x(71)` and `x(72)`.

A vector `v` gives the logit
`y = clamp(sum over j of (x(j) * (v(j) >> 4) >> 8) >> 8, -2815, 2815)`, where
the inner shifts apply to each product and the last one to the sum. Five final
weights `u`, initially 209,715, are selected by `partial`. The mixed logit is
`z = clamp(sum of y(k) * u(k) >> 20, -2815, 2815)`.

There are three refinements: `F1` with row `partial`, `F2` with row
`(r1, partial)` and `F3` with row `hash(partial | (R & 0xffff) << 8, 99) >> 16`.
The probability for the coder is
`p = clamp(squash(z) + F1(z) + F2(z) + F3(z) + 2 >> 2, 1, 65535)`.

The fast and slow probabilities, the weight vectors and the final weights exist
separately for each context set. Everything else is shared.

## Learning

When the bit `y` is known, every adaptive probability used above learns it:
`fast`, `order0`, `order1` and `order2` with limit 255, `slow` and the numeric
tables with limit 1,000, and the refinements as defined. This includes `fast`
and `slow` for `s(i) = 0`. A match that made a prediction learns whether it was
right, with limit 1,023. History `node` in the copy of each context receives
the bit `y`.

The final weights change by
`u(k) = clamp(u(k) + (y(k) * e + 8192 >> 14), -2^23, 2^23)` with
`e = (65536 * y - squash(z)) * 600 >> 10`.

For the weight vectors, let `E` be the sum of `x(j)^2 >> 10` over all inputs,
`rate = 1400 + 24576000 / (4096 + P)` and
`g = min(rate * 80000 / (20000 + E), 8000)`. A vector with logit `y(k)` changes
by `v(j) = clamp(v(j) + (x(j) * e + 8192 >> 14), -2^23, 2^23)` with
`e = (65536 * y - squash(y(k))) * g >> 10`.

After the eighth bit and the return of the copies, the byte is appended to the
history and the text state, then the numeric state of a record frame advances,
and then both matches.

## Matches

The long match has a minimum of `L = 8` bytes and the short match of `L = 4`.
Each has an index of `2^(m + 2)` integers, a source position, a length, eight
bits of recent misses and an expected byte, all initially zero, and 256
adaptive probabilities that start as `(3 * 2^20, 3)`.

A match predicts if its source is not zero and its expected byte agrees with
the known bits of the current byte. Let `n = min(length, 63)`, and
`b = n` if `n < 16`, else `12 + n / 4`. The logit of adaptive probability
`b + 32 * (misses mod 8)` is the input for an expected one, and its negation the
input for an expected zero. The confidence level is `1 + b / 6`. Without a
prediction the input and the level are zero.

After a byte `c` has been appended:

1. If the source is not zero, the length grows by one, up to 65,535, if it is
   not zero and `c` is the expected byte; otherwise it becomes zero.
   `misses = (2 * misses + [c is not the expected byte]) mod 256`, the source
   grows by one, and it becomes zero if `misses = 255`.
2. Entry `spread(R << 64 - 8 * L mod 2^64, m + 2)` of the index is read as the
   candidate and replaced by `P mod 2^32`.
3. If the length is zero and the candidate is not, let
   `d = (P - candidate) mod 2^32` and `q = P - d`. If `1 <= d < 64 * 2^m`, count
   the consecutive `j = 1, 2, ...` with `H[q - j] = H[P - j]`, up to
   `min(400, q)`. If the count is at least 4 it becomes the length, `q` becomes
   the source, and the misses become zero.
4. The expected byte is `H[source]`, or zero if the source is zero.

## Numeric predictions

A record frame is also read as integers of `width = 2^w` bytes in the byte order
of its flags. Every sample starts at a multiple of the width. Its channel is
`(P mod item) / width`.

Each of 32 channels has sixteen weights and three errors. At the beginning of a
record frame whose item, row, width or byte order differs from the previous
record frame, and of the first record frame, the weights become zero and the
errors 4,096. If the row is not zero, weight 8 becomes 49,152 instead. Other
frames leave this state unchanged.

At the beginning of a record frame and after each complete sample, the next
sample is predicted. `S(d)` is the sample at `P - d`, or zero if `d > P`,
`n = 8 * width`, `scale = max(n - 24, 0)`, and
`D(a, b) = signed(a - b, n) >> scale`.

| Feature | Value |
| --- | --- |
| `f(j)`, `j < 8` | `D(S((j + 1) * item), S((j + 2) * item))` |
| `f(8)` | `D(S(row), S(row + item))` |
| `f(9)` | `D(S(row), S(item))` |
| `f(10)` | `D(S(row - item), S(row))`, where the first sample is zero unless `row > item` |
| `f(11)` | `D(S(row), S(2 * row))` |
| `f(12)`, `f(14)` | `D(S(d), S(d + item))` for `d = width` and `d = 2 * width` |
| `f(13)`, `f(15)` | `D(S(d), S(d + row))` for the same `d` |

Features 8 through 11, 13 and 15 are zero if the row is zero, and features 12
through 15 are zero unless `item > d`. With the channel's weights `a`, the three
predictions are:

1. `S(item) + ((sum of f(j) * a(j)) + 32768 >> 16 << scale)`
2. `S(item) + S(row) - S(row + item)`, or `2 * S(item) - S(2 * item)` if the row is zero
3. `S(item)`

The spread of each prediction is `qlog` of the channel's error.

For each bit, let `o` be the number of bytes of the sample already known, and
`known` their sum with each byte in its place. The place of the next byte is
`h = 8 * o`, or `h = n - 8 - 8 * o` for big-endian samples. Let
`middle = known + (((2 * partial + 1) << 7 - t & 255) << h)`. For each
prediction `q`, `delta = signed(q - middle, h + 8)`, or `signed(q - middle, n)`
for big-endian samples. Then

- `near = clamp(qlog(256 * |delta|) - spread + 14, 0, 31)`,
- `wide = clamp(4 * (15 - t + h) - spread + 16 >> 1, 0, 15)`.

The input is the logit of entry
`16384 * [delta < 0] + 512 * near + 32 * wide + 8 * o + t` in a table of 32,768
adaptive probabilities. Each of the three predictions has its own table. The
sharpness is `wide` of the first prediction.

When a sample `s` is complete, each error `e` of its channel becomes
`e + (256 * |signed(s - q, n)| - e >> 3)`. Let
`miss = signed(s - q, n) >> scale` for the first prediction, `E` be 256 plus the
sum of `f(j)^2`, and `g = 2^28 * |miss| / E` with the sign of `miss`. Then
`a(j) = clamp(a(j) + (f(j) * g + 65536 >> 17), -2^20, 2^20)`. The next sample is
predicted after this.

## Reader requirements for version 2

Reject unknown models, exponents and context sets, invalid record structures,
second spellings of a number or a frame, payloads other than the writer's,
mismatched checksums, truncation, and bytes after the last checksum. Enforce the
caller's decoded-byte limit before decoding each frame. Check the first frame's
header before allocating the model.

The history, bit-history table and match indexes take `416 * 2^m` bytes, which
is 208 MiB for `m = 19`. The remaining tables take about 20 MB for any `m`.
