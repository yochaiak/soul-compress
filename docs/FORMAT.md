# SOUL Compress archive format version 1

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
