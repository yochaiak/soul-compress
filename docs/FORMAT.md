# SOUL Compress archive format version 1

The eighth byte of an archive is its format version.
[Version 2](#soul-compress-archive-format-version-2) and
[version 3](#soul-compress-archive-format-version-3) are specified below.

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

# SOUL Compress archive format version 3

A version 3 archive stores one byte stream as independent frames. The model
predicts half a byte at a time, all sixteen values at once, and learns from each
one. A small head tells every frame which contexts to use; everything else is
learned from the frame itself. As no frame depends on another, frames can be
written and restored in parallel and in any order.

The model combines published ideas: context modelling (Cleary and Witten,
1984), mixing of predictions with weights that learn online (Mahoney, 2005),
here for sixteen symbols instead of two, least-mean-squares adaptation (Widrow
and Hoff, 1960), asymmetric numeral systems (Duda, 2013) and the conversion of
branch distances to targets, which many archivers use. SOUL Engine takes no
part in this representation.

The notation of version 2 applies, but `P` counts the bytes of the frame and
`r1`, `r2` and `R` refer to the bytes of the frame. Moreover
`sat(x) = clamp(x, -32768, 32767)`. Bytes are written in hexadecimal in tables.

## Framing of version 3

| Header field | Bytes | Contents |
| --- | ---: | --- |
| Signature | 8 | `53 4f 55 4c 43 4d 50 03` |
| Model | 1 | 1, the model specified here |
| Frame exponent `f` | 1 | 16 through 24 |

At least one frame follows.

| Frame field | Bytes | Present in | Contents |
| --- | ---: | --- | --- |
| Flags | 1 | All frames | See below |
| Decoded length | 1 to 4 | The last frame | Varint, 1 through `2^f` |
| Plan | 39 to 41 or 75 to 77 | Coded frames | See below |
| Payload length | 1 to 4 | Coded frames | Varint, less than the decoded length |
| Body | Variable | All frames | The payload, or the bytes of a stored frame |
| Checksum | 4 | All frames | CRC-32 of the header, and of the head and the decoded bytes of each frame so far |

| Flag bits | Meaning |
| --- | --- |
| 0 | The frame is stored |
| 1 | The frame is the last one |
| 2 | The large model is used |
| 3 | Zero |
| 4 to 7 | Transform: 0 none, 1 x86, 2 ARM64. Others are invalid |

In a stored frame, bits 2 through 7 are zero. Every frame except the last
decodes to exactly `2^f` bytes. EOF must follow the last checksum. An empty
stream has one stored frame with decoded length zero; no other frame may be
empty. Varints are those of version 2.

The checksum continues over the 10 header bytes, the head and the decoded bytes
of the first frame, those of the second and so on, as in version 2. A reader
that works on several frames at once can combine their separate checksums.

| Plan field | Bytes | Contents |
| --- | ---: | --- |
| Item | 1 | 1 through 255 |
| Row | 1 to 3 | Varint, 0 through 65,535 |
| Contexts | `C` | Numbers from the table of contexts |
| Runs | `K` | Numbers from the table of contexts, the first one 1 through 8 |
| Direct contexts | 4 | Numbers from the table of contexts |
| Evidence codes | `2 * (C + K)` | One for each context and then for each run, first for upper and then for lower halves |

| Size of the model | Small | Large |
| --- | ---: | ---: |
| Contexts `C` | 8 | 16 |
| Runs `K` | 3 | 7 |
| Slots of each context | `2^15` | `2^17` |
| Entries of the first run | `2^20` | `2^21` |
| Entries of each other run | `2^16` | `2^16` |
| Rows of each direct context | `2^13` | `2^14` |

The writer may choose any valid plan; it affects only the size.

## Chunks

The payload has one chunk for every 65,536 bytes of the frame. The last chunk
may stand for fewer bytes. A chunk begins with a varint `n`.

If `n` is zero, the bytes of the chunk follow as they are. The model does not
see them, but a restart of the text state follows, as defined below.

Otherwise an 8-byte state `x` and `n - 1` words of four bytes follow, all
little-endian. `x` must be at least `2^31`. For every symbol, the model gives a
start `b` and a width `w` to each possible value, so that the intervals
`b..b + w - 1` divide the range from 0 to 32,767. The symbol is the one whose
interval contains `v = x mod 2^15`. Then `x = w * (x >> 15) + v - b`, and if
`x < 2^31`, `x = x * 2^32 + (the next word)`. After the last symbol of a chunk,
`x` must be `2^31` and no word may remain.

A writer goes through the symbols of a chunk in reverse. It starts with
`x = 2^31`. For each symbol, if `x >= w * 2^48`, it puts `x mod 2^32` before the
words written so far and sets `x = x >> 32`. Then
`x = (x / w) * 2^15 + x mod w + b`.

## Contexts of version 3

A context is a source, reduced by a mask: its value is `source & mask`.

| Source | Value |
| --- | --- |
| `last` | `R` |
| `word` | `word0` |
| `pair` | `word0 ^ word1 * D` |
| `gap` | `word0 ^ word2 * D` |
| `after` | `after1[r1] & 0xffffff \| r1 << 24 \| after2[r1 \| r2 << 8] << 32` |
| `class` | `classes & 0xffffff \| r1 << 24` |
| `place` | `P & 255 \| R << 8` |
| `line` | `min(P - line, 255) \| up << 8 \| r1 << 16 \| start << 32`, where `up` is the byte at `previous + P - line` if that is before `line`, else 0 |
| `marks` | `marks \| word0 << 32` |
| `field` | `prefix ^ field << 48` |
| `cell` | `a \| b << 8 \| r1 << 16` |
| `row` | `N \| r1 << 8 \| r2 << 16 \| back(row - 1) << 24 \| back(row + 1) << 32 \| back(2 * row) << 40 \| (P mod row) << 48` |
| `item` | `P mod item \| W << 8 \| back(2 * item) << 16 \| r1 << 24 \| r2 << 32 \| N << 40` |
| `slope` | `P mod item \| ((N + W - NW) & 255) << 8 \| ((W - NW) & 0xf8) << 16 \| ((2 * W - back(2 * item) + 256) & 0x3ff) << 32` |

All values are taken modulo `2^64`, and `D = 0x123456789abcdef1`. `back(d)` is the
byte `d` positions before the next one, or zero if `d = 0` or `d > P`.
`N = back(row)`, `W = back(item)` and `NW = back(row + item)`. If the row is
zero, `N`, `NW`, `back(row - 1)`, `back(2 * row)` and `P mod row` are zero, while
`back(row + 1)` is `r1`.

For `cell`, let `q = above[min(field, 63)] + P - origin`. Then `a` is the byte at
`q` if `q < line` and `b` the one at `q + 1` if `q + 1 < line`. Each is zero
otherwise, and both are zero if the list has no such field.

| Source | Numbers and masks |
| --- | --- |
| `last` | 0: `0`, 1: `ff`, 2: `ffff`, 3: `ffffff`, 4: `ffffffff`, 5: `ffffffffff`, 6: `ffffffffffff`, 7: `ffffffffffffff`, 8: `ffffffffffffffff`, 11: `ff00`, 12: `ffff00`, 13: `ff0000`, 14: `ff000000`, 15: `ff00ff`, 16: `f0f0ff`, 17: `f0f0f0f0`, 18: `e0e0e0e0e0e0`, 19: `ffff0000`, 21: `f0ffff`, 31: `ffff0000ffff`, 32: `ff00ff00`, 62: `dfdfdfdf`, 63: `ffffff00` |
| `word` | 9: `ffffffffffffffff` |
| `pair` | 10: `ffffffffffffffff` |
| `gap` | 23: `ffffffffffffffff` |
| `after` | 24: `ffffff`, 25: `ffffff000000`, 26: `ffffff00000000`, 60: `ffff` |
| `class` | 27: `ffffff`, 61: `ff000fff` |
| `place` | 20: `ff00000003`, 30: `ff0f`, 59: `ffff03` |
| `line` | 28: `ffff`, 58: `ffffffff00ff0000` |
| `marks` | 29: `ffffffffffffffff` |
| `field` | 56: `ffffffffffffffff` |
| `cell` | 57: `ffffff` |
| `row` | 40: `ffff0000000000ff`, 41: `ff00ffff`, 42: `ff00000000ff`, 43: `ffff00000000ff00`, 44: `ffff`, 45: `ffffff`, 46: `ff0000ffff`, 47: `ffff000000ffff00` |
| `item` | 49: `ffff`, 50: `ffffff`, 51: `ffff0000ff`, 52: `ff00ffff`, 54: `ff000000ffff`, 55: `ff0000ff` |
| `slope` | 48: `ffffff`, 53: `ffff000000ff` |

**Text state.** It is updated after every byte `c` that the model codes, from
the state before this byte:

- `after1[r1] = (after1[r1] << 8 | c) mod 2^32`, and in the same way
  `after2[r1 | r2 << 8]`. Both start with zeros.
- `classes = (classes << 3 | class(c)) mod 2^32`. The class is 1 for `a` to `z`,
  2 for `A` to `Z`, 3 for digits, 4 for space and tab, 5 for line feed and
  carriage return, 6 for other bytes below 32, 7 for bytes from 128 and 0 for
  the rest.
- If `c` is a letter or at least 128,
  `word0 = (word0 + c' + 1) * M mod 2^64`, where `c'` is `c` with capital letters
  as small ones and `M = 0x2f0b4c472f0b4c47`. Otherwise, if `word0` is not zero,
  `word2 = word1`, `word1 = word0` and `word0 = 0`.
- If `c` is below 128 and neither a letter nor a digit,
  `marks = (marks << 8 | c) mod 2^32`.
- If `c` is a line feed, `previous = line`, `line` is the position after `c`,
  `start = 0`, the list `above` becomes the list `fields`, `fields` becomes
  empty, and field 0 begins after `c`.
- Otherwise, `start = start << 8 | c` if `c` is one of the first four bytes of
  its line. After a comma, semicolon, tab or vertical bar, the next field begins
  after `c`. After any other byte, `prefix = (prefix + c + 1) * M mod 2^64`.

When field `k` begins, `field = k`, `prefix = 0`, `origin` is the position of its
first byte, and `fields[k] = origin` if `k < 64`.

A restart sets `word0`, `word1`, `word2`, `classes`, `marks` and `start` to zero,
`line` and `previous` to the current position, both lists of fields to empty
ones, and then begins field 0. It happens at the beginning of a frame and after
every chunk of raw bytes. `after1` and `after2` stay as they are.

## State of the model

Let `h(v) = (v * A + B) mod 2^64`, with `A` and `B` as in version 2. At the
beginning of a frame, everything is zero except where a value is given.

**Slots.** A slot has sixteen bytes, one for each value of a half byte. The low
five bits of a byte are the state of that value. The high three bits of all
bytes are a tag. For the value `v` of a context, the slot of the
upper half is number `h(v) >> 64 - s` in the part of the context, where each part
has `2^s` slots. The slot of the lower half has the number of the upper one,
`^ CHILD[upper]`. The tag is `T = (h(v) >> 14) & 0xe0e0e0e0`, where byte `i mod 4`
of `T`, counting from the lowest, belongs to byte `i` of the slot. If the tag of
a slot is not `T`, all its states count as zero.

**Runs.** An entry of a run has a 16-bit tag, a byte and a state from 0 to 63.
The entry for the value `v` of a run is number `h(v) >> 64 - s` of `2^s`. The
tag is `(h(v) >> 24) mod 2^16`. If the tag of the entry differs, the byte and
the state count as zero.

The first run also stores a position. If its number is `k`, its entry is number
`8 * (h(u) >> 67 - s) + (h(v) >> 61)` of `2^s`, where
`u = R >> 8 & 2^(8 * (k - 1)) - 1` consists of the bytes of `v` without the last
one. (Therefore its place in memory is known a byte in advance.)

**Direct rows.** A row has sixteen signed 16-bit numbers. The row of the upper
half is number `h(v) >> 64 - s` of the `2^s` rows of the context, and that of the
lower half has the same number, `^ CHILD[upper]`.

**Weights.** There are `C + K + 1` inputs: the contexts, then the runs, then the
match. Three lists of weight vectors, `W1` with 16 vectors and `W2` and `W3` with
512, have one signed 16-bit weight for each input. The weights in `W1` start as
4,096.

**Match.** A match has a source position and a length, which is zero without a
match. Its byte is the one at the source position. Four shares `long` start as
`32600 * 2^16`.

**Dither.** A 32-bit counter.

`CHILD` moves from the slot or row of an upper half to those of the lower half. The
most common upper halves stay within 128 bytes.

`CHILD`:

```text
 5  8  3  4  6  7  1  2 16  9 10 11 12 13 14 15
```

## Coding a byte

1. If the length of the match is at least 24, let
   `k = min(e, 3)`, where `2^e` is the highest power of two up to
   `length / 24`. If `long[k] >= 32735 * 2^16`, one symbol says whether the byte
   of the match comes next. Yes has the start 0 and the width
   `w = long[k] >> 16`, and no the start `w` and the width `32768 - w`. If yes,
   this is the byte: `long[k]` learns a hit, the length and the source grow by
   one, the text state is updated, and nothing else happens. If no, `long[k]`
   learns a miss, the length becomes zero and the following steps code the byte.
2. The upper half is predicted, coded and learned, and then the lower half.
3. The runs learn the byte, the match advances, and the text state is updated.
4. If step 1 coded a no and the length is zero, it becomes 1. If the length was
   at least 24 in step 1 but the share was too low for a symbol, `long[k]` learns
   whether the byte of the match was right.

A hit adds `32760 * 2^16 - long[k] >> 7` to the share. A miss subtracts
`long[k] - 8 * 2^16 >> 7`.

## Prediction of a half

The evidence of input `i` is a number `e(i, s)` for each value `s` of the half.

- For a context, it is the entry of its evidence curve for the state of `s`.
- For a run, it is the entry of its curve for the state of the run if `s` is the
  expected value, and otherwise zero. A byte expects its upper half first. It
  expects its lower half if its upper half was right, and otherwise nothing.
- For the match, it is `MATCH[min(length, 64)]` for the value that the byte of
  the match expects, and zero for others.

An evidence code `c` stands for the curve with number `c & 15`, separate for
contexts and runs, with every entry `y` replaced by
`clamp(y * SCALE[c >> 4] + 32 >> 6, -112, 112)`.

The weight of input `i` is `w(i) = sat(sat(W1[a][i] + W2[b][i]) + W3[c][i])`. The
class of the match is 0 for length 0, 1 below 8, 2 below 12, 3 below 16, 4 below
24, 5 below 32, 6 below 64 and 7 from there on. It chooses the vector of the
first list, and the last two bytes choose the others:

| Half | `a` | `b` | `c` |
| --- | --- | --- | --- |
| Upper | `class` | `r1` | `r2` |
| Lower | `8 + class`, or 8 if the upper half was not that of the match | `256 + 16 * upper + (r1 >> 4)` | `256 + 16 * upper + (r2 >> 4)` |

For each value `s`, four sums start as zero, except that sum 0 starts as
`(d0 >> 3) + (d1 >> 3) + (d2 >> 2) + (d3 >> 2)`, where `d0` to `d3` are the numbers
for `s` in the four direct rows. Then every input in turn changes sum `i mod 4`
to `sat(sum + (64 * e(i, s) * w(i) + 16384 >> 15))`. The score of `s` is
`sat(sat(sum 0 + sum 1) + sat(sum 2 + sum 3))`, in units of 1/512 bit.

Let `z` be the highest score minus the score of `s`, and
`part(s) = (32767 - ((z & 511) << 5)) >> (z >> 9)`. With
`scale = (32752 << 15) / (sum of all parts)`, the width of `s` is
`1 + (part(s) * scale >> 15)`. The start of a value is the sum of the widths of
the smaller ones. Value 15 also receives what remains up to 32,768.

## Learning from a half

Let `dither = (dither + 0x9e3779b9) mod 2^32`, `d = dither >> 16` and
`n = 5 + [P >= 8192] + [P >= 65536]`. For each value `s`,

- `gradient = target - width(s)`, where the target is 32,753 for the value that
  occurred and 1 for the others, and
- `g(s) = sat(gradient + (d >> 8)) >> 8`.

Then, with everything as it was in the prediction:

- In all three vectors that were chosen, the weight of input `i` becomes
  `sat(weight + step)` with
  `step = sat((sum over s of e(i, s) * g(s)) + d mod 2^n) >> n`.
- Each number of the four direct rows becomes `sat(number + (g(s) << 7 - n))`.
- In the slot of each context, the state of the value that occurred becomes
  `HIT[state]` and that of every other value `MISS[state]`. The tag becomes `T`.

A state of a value stands for how often it occurred in its context and how many
other values did. `HIT` and `MISS` give the next state for the states from 0 to 31.

`HIT`:

```text
 1  2  3  4  5  6  7  8  9 10 11 12 13 14 14 16
17 18 19 20 21 22 22 24 25 26 27 27 24 25 26 27
```

`MISS`:

```text
 0 15 16 16 17 17 18 18 19 19 20 20 21 21 22 23
24 24 25 25 26 26 27 28 29 29 30 30 28 29 29 30
```

## Learning from a byte

Each run compares its byte with the byte `c` that occurred. The low five bits of
a state count repetitions, up to 31, and 32 is added once the byte has changed:
if the state is zero, it becomes 1. If the bytes are equal, the count grows by
one unless it is 31. Otherwise the state becomes 33. Then the entry receives the
tag of `v`, the byte `c` and the new state, and that of the first run the
position `P` of `c`.

If the first run had a state above zero and the right byte, its old position plus
one is the candidate for a match. The match advances as follows:

1. If the length is not zero and the byte of the match is `c`, the length grows
   by one. Otherwise it becomes 1 if it was at least 16, and else 0.
2. If there is a candidate and the length is below 7, the candidate becomes the
   source. The length becomes one plus the number of equal bytes before both
   positions `P` and `candidate - 1`, counted backwards from there, up to 32.
3. If not, the source grows by one, and a length of 5 becomes 7.

After a chunk of raw bytes the length is zero.

## Transforms

A transform applies to all bytes of a coded frame, including those in chunks of
raw bytes. A reader undoes it after the last chunk; the model works with the
transformed bytes. `L` is the decoded length of the frame.

**x86.** For each position `p` from 0 up to `L - 5`: if the byte at `p` is `e8` or
`e9` and the byte at `p + 4` is `00` or `ff`, the four bytes from `p + 1` are a
little-endian integer `v`. They are replaced by `signed(v - p, 25)` as a 32-bit
integer. A writer adds `p` instead and goes from `L - 5` down to 0.

**ARM64.** For each `i` below `L / 4`, let `v` be the little-endian integer in the
four bytes from `4 * i`.

- If `v >> 26 = 0x25`, the low 26 bits of `v` become `(v - i) mod 2^26`.
- If `v & 0x9f000000 = 0x90000000`, let
  `q = signed((v >> 5 & 0x7ffff) << 2 | (v >> 29 & 3), 21)`. If `q` is in
  `-2^17..2^17-1`, it becomes `signed(q - (i >> 10), 18)`, in the same places.

A writer adds instead.

## Evidence curves

In units of 1/16 bit, the evidence of a match of each length from 0 to 64 is

`MATCH`:

```text
  0  23  35  46  58  23  30  37  44  48  53  58  62  65  67  69
 76  76  76  76  76  76  76  76  83  83  83  83  83  83  83  83
 90  90  90  90  90  90  90  90  97  97  97  97  97  97  97  97
 97  97  97  97  97  97  97  97  97  97  97  97  97  97  97  97
106
```

The scales of evidence codes are

`SCALE`:

```text
 16  19  23  27  32  38  45  54  64  76  91 108 128 152 181 215
```

The following 16 curves, one in each line, have the entries for the states 0 to 31
of a context.

`CONTEXT`:

```text
  0 -37  79 105 102 120 109 120 120 120 120 120 120 120 120 -55  25  64  78  89  88  94  95 -70  70  26  51  25 -120 -51  58   0
  0 -16  72  78  83  86  87  88  94  91  94  94  94  94  94 -13  33  45  53  58  64  63  67   3  13  61  51  29  61  49  59   0
  0  27  47  64  74  80  85  88  92  94  96  96  96  96  95  25  39  51  57  61  65  68  75  26  38  65  63  71  20  53  66   0
  0  30  70  81  80  86  85  90  91  91  94  94  94  94  94   1  35  48  52  58  62  65  68   5  17  45  65  76  23  38  47   0
  0  32  46  59  67  74  78  82  84  86  87  87  87  87  88  25  38  46  52  55  59  62  69  25  36  49  54  67  19  36  51   0
  0  32  51  66  76  81  84  89  91  94  94  94  94  94  94  26  39  48  54  59  64  66  72  24  34  54  76  55  26  54  65   0
  0  34  44  55  65  74  80  85  89  92  94  95  95  95  95  31  41  50  54  59  62  66  72  34  48  77  77  67  31  78  68   0
  0  35  45  56  61  68  70  74  76  79  79  79  79  79  79  32  36  43  45  50  53  55  58  27  35  44  46  51  26  41  45   0
  0  37  54  67  75  81  84  88  91  93  94  94  94  94  94  34  42  49  55  59  63  65  71  30  39  53  53  57  25  54  56   0
  0  38  56  69  76  83  87  91  93  94  94  94  94  94  94  33  40  49  54  59  63  67  69  28  38  47  46  51  25  44  48   0
  0  41  50  58  63  71  77  82  85  89  92  94  94  94  94  42  47  54  57  59  62  65  72  38  52  71  71  75  35  65  74   0
  0  43  59  70  78  83  86  90  93  95  95  95  95  95  95  32  43  52  56  61  64  67  71  27  37  48  52  59  21  39  48   0
  0  49  62  70  75  83  85  89  90  93  94  94  94  94  92  32  44  53  57  60  64  67  72  26  40  53  60  70  20  31  57   0
  0  53  61  66  72  77  80  85  87  90  91  94  94  94  93  41  46  53  55  59  62  65  71  37  50  66  64  68  31  54  63   0
  0  53  64  73  74  79  82  86  89  91  93  95  95  95  95  37  42  50  53  58  60  64  69  31  46  65  63  69  26  44  55   0
  0  93  18  50  72  80  81  91  88  93  91  94  94  94  67  90  17  48  56  60  64  66  59  52   9  69  45  10  41  -3  57   0
```

These 16 curves have the entries for the states 0 to 63 of a run.

`RUN`:

```text
  0  21  44  51  54  57  59  60  61  62  64  65  66  66  66  66  66  66  66  66  66  66  66  66  66  66  66  66  66  66  66  66   0 -29   8  27  31  38  38  43  45  44  48  49  51  52  50  54  54  55  56  57  57  58  59  60  60  60  61  62  62  63  63  54
  0  23  53  68  78  83  86  88  89  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  14 -29 -20  13  37  43  51  53  58  61  64  67  69  72  72  75  76  77  78  81  81  81  83  84  85  86  87  87  88  89  92
  0  25  52  70  76  82  85  88  90  92  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0 -11   6  20  28  40  41  50  53  58  52  65  69  72  70  73  74  77  78  80  81  82  79  83  83  85  85  87  88  89  89  89
  0  37  56  65  72  76  80  82  85  88  90  91  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  30  31  36  46  54  57  62  65  67  69  70  72  74  75  77  78  79  80  81  82  83  84  84  85  87  87  88  88  89  89  94
  0  38  55  65  70  75  76  79  81  83  83  85  85  85  85  85  85  85  85  85  85  85  85  85  85  85  85  85  85  85  85  85   0  30  -5  -6  13  31  40  43  48  50  54  57  61  62  64  65  66  68  70  70  72  73  74  74  76  76  78  78  79  80  80  82
  0  38  56  69  75  83  85  89  89  92  92  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  12  20  27  33  41  45  50  49  58  59  65  61  69  71  73  70  77  78  79  79  81  82  83  80  85  86  86  87  88  89  86
  0  39  59  70  75  78  82  84  87  89  90  92  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  20  29  40  47  53  54  60  61  66  68  70  72  72  75  75  76  77  79  81  81  82  83  83  84  86  85  87  88  89  90  94
  0  42  59  66  72  78  81  83  86  89  91  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0   6  30  41  47  49  57  60  64  66  67  70  72  73  75  76  78  78  79  81  82  83  84  84  85  87  87  88  88  88  89  93
  0  43  59  67  72  77  80  83  85  88  90  92  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  16  36  38  50  53  58  64  65  66  69  70  72  74  75  76  78  79  80  81  82  83  83  85  85  86  87  87  88  89  90  94
  0  43  60  67  70  75  80  84  85  88  89  91  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  73   8  30  28  55  46  59  62  64  69  70  71  72  73  76  77  79  78  81  82  83  83  84  85  87  87  88  88  88  84  88
  0  45  56  63  68  71  73  75  76  77  77  79  79  79  79  79  79  79  79  79  79  79  79  79  79  79  79  79  79  79  79  79   0  21  26  28  32  36  38  40  41  46  41  50  51  55  57  59  58  61  63  65  66  67  69  69  69  70  71  72  72  74  73  72
  0  45  58  67  72  78  81  84  86  88  89  92  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  26  12  40  46  60  50  60  63  67  69  71  72  74  75  77  78  79  80  82  79  83  84  85  86  87  87  88  89  89  91  81
  0  46  57  63  67  71  73  75  77  79  80  82  83  85  84  84  83  84  84  83  85  83  84  84  84  84  84  83  84  83  83  83   0  32  50  51  51  56  50  57  57  52  58  58  59  64  55  66  66  69  70  72  71  73  74  75  75  75  77  76  77  79  78  68
  0  46  61  69  69  75  80  82  86  88  90  92  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  65  25  33  51  41  52  55  63  64  68  69  70  73  75  77  77  79  80  81  82  81  84  84  85  86  87  88  88  89  89  88
  0  53  58  70  75  77  81  84  86  88  90  92  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  24  36  44  46  56  54  55  60  65  64  69  70  72  72  76  74  77  79  81  81  82  84  83  85  86  86  88  88  89  89  89
  0  88  61  75  75  81  82  86  87  89  90  91  93  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94  94   0  36  45  45  42  48  44  56  65  44  62  63  66  67  51  72  74  74  79  78  78  80  83  83  84  85  87  87  87  89  89  94
```

## Reader requirements for version 3

Reject unknown models, frame exponents, transforms and contexts, invalid record
structures, second spellings of a number or a frame, payloads that do not end as
stated, mismatched checksums, truncation, and bytes after the last checksum.
Enforce the caller's decoded-byte limit before decoding each frame.

The tables take 13.5 MiB for the small and 51.5 MiB for the large model. A
reader needs them once for each frame that it decodes at the same time, together
with the payload and the decoded bytes of that frame.
