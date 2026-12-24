//! Streaming SOUL Compress archives.
//!
//! Version 1 ([`compress`]) stores exact Scope observations or literal blocks
//! and holds at most one block with its packed observations. It does not make
//! ordinary files smaller. Version 2 ([`cm::compress`]) codes every byte with
//! an online-learned context-mixing model and holds that model plus two
//! frames. Version 3 ([`fast::compress`]) does the same with a model for
//! vector instructions, which is many times faster, and with independent
//! frames for several threads. [`decode`], [`decompress`] and [`verify`] read
//! all of them. File hosts should publish restored output only after
//! decompression returns success.

#![deny(unsafe_code)]

pub mod cm;
pub mod fast;
mod records;
mod scope;

use crc32fast::Hasher;
use std::io::{self, Read, Write};

const MAGIC: &[u8; 8] = b"SOULCMP\x01";
const FRAMING_BYTES: u64 = 9;
const END_BYTES: u64 = 8;
const LITERAL: u8 = 0;
const SCOPE: u8 = 1;

/// Maximum decoded size of an individual archive block.
pub const BLOCK_BYTES: usize = 65_536;

/// Complete accounting for an encoded or validated version 1 archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub original_bytes: u64,
    pub archive_bytes: u64,
    pub literal_blocks: u64,
    pub scope_blocks: u64,
}

/// Complete accounting for a validated archive of any version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    V1(Stats),
    V2(cm::Stats),
    V3(fast::Stats),
}

impl From<Report> for Stats {
    /// Frames kept as raw bytes count as literal blocks. Coded frames have no
    /// version 1 counterpart and appear only in the version's own statistics.
    fn from(report: Report) -> Self {
        match report {
            Report::V1(stats) => stats,
            Report::V2(stats) => Stats {
                original_bytes: stats.original_bytes,
                archive_bytes: stats.archive_bytes,
                literal_blocks: stats.stored_frames,
                scope_blocks: 0,
            },
            Report::V3(stats) => Stats {
                original_bytes: stats.original_bytes,
                archive_bytes: stats.archive_bytes,
                literal_blocks: stats.stored_frames,
                scope_blocks: 0,
            },
        }
    }
}

/// Write a deterministic version 1 archive of the input, returning its complete size.
pub fn compress(mut input: impl Read, mut output: impl Write) -> io::Result<Stats> {
    let mut stats = Stats {
        archive_bytes: MAGIC.len() as u64 + END_BYTES,
        ..Stats::default()
    };
    let mut block = vec![0u8; BLOCK_BYTES];
    let mut packed = vec![0u8; scope::PACKED_BYTES];
    let mut stream_checksum = Hasher::new();

    output.write_all(MAGIC)?;
    loop {
        let len = fill(&mut input, &mut block)?;
        if len == 0 {
            break;
        }

        let source = &block[..len];
        let (kind, payload) = match scope::encode(source, &mut packed) {
            Some(encoded) if encoded.len() < source.len() => (SCOPE, encoded),
            _ => (LITERAL, source),
        };
        stats.add_block(len, payload.len(), kind)?;

        output.write_all(&(len as u32).to_le_bytes())?;
        output.write_all(&[kind])?;
        output.write_all(payload)?;
        output.write_all(&crc32fast::hash(source).to_le_bytes())?;
        stream_checksum.update(source);

        if len < BLOCK_BYTES {
            break;
        }
    }

    output.write_all(&0u32.to_le_bytes())?;
    output.write_all(&stream_checksum.finalize().to_le_bytes())?;
    output.flush()?;
    Ok(stats)
}

/// Reconstruct an archive of any version while enforcing the caller's total output limit.
///
/// This writes blocks after checking each block's checksum. An error may
/// leave previously decoded blocks in the output. Hosts publishing a file
/// can instead stage the output until this function succeeds.
pub fn decompress(
    input: impl Read,
    output: impl Write,
    max_output_bytes: u64,
) -> io::Result<Stats> {
    decode(input, output, max_output_bytes).map(Stats::from)
}

/// Like [`decompress`], but report the accounting native to the archive's version.
pub fn decode(input: impl Read, output: impl Write, max_output_bytes: u64) -> io::Result<Report> {
    decode_with_threads(input, output, max_output_bytes, 1)
}

/// Like [`decode`], but work on as many frames of a version 3 archive at once.
/// Every thread holds a model and up to three frames.
pub fn decode_with_threads(
    mut input: impl Read,
    output: impl Write,
    max_output_bytes: u64,
    threads: usize,
) -> io::Result<Report> {
    let mut header = [0; MAGIC.len()];
    input.read_exact(&mut header)?;
    match &header {
        MAGIC => decompress_v1(input, output, max_output_bytes).map(Report::V1),
        cm::MAGIC => cm::decompress(input, output, max_output_bytes).map(Report::V2),
        fast::MAGIC => fast::decompress(input, output, max_output_bytes, threads).map(Report::V3),
        _ => Err(invalid("unsupported archive signature or version")),
    }
}

fn decompress_v1(
    mut input: impl Read,
    mut output: impl Write,
    max_output_bytes: u64,
) -> io::Result<Stats> {
    let mut stats = Stats {
        archive_bytes: MAGIC.len() as u64 + END_BYTES,
        ..Stats::default()
    };
    let mut block = vec![0u8; BLOCK_BYTES];
    let mut packed = vec![0u8; scope::PACKED_BYTES];
    let mut stream_checksum = Hasher::new();
    let mut short_block = false;

    loop {
        let len = read_u32(&mut input)? as usize;
        if len == 0 {
            break;
        }
        if len > BLOCK_BYTES || short_block {
            return Err(invalid("noncanonical block size"));
        }
        if (len as u64) > max_output_bytes - stats.original_bytes {
            return Err(invalid("archive exceeds the output limit"));
        }
        short_block = len < BLOCK_BYTES;

        let mut kind = [0];
        input.read_exact(&mut kind)?;
        let decoded = &mut block[..len];
        let payload_len = match kind[0] {
            LITERAL => {
                input.read_exact(decoded)?;
                len
            }
            SCOPE => {
                let len =
                    scope::packed_len(len).ok_or_else(|| invalid("invalid Scope record count"))?;
                input.read_exact(&mut packed[..len])?;
                scope::decode(&packed[..len], decoded)?;
                len
            }
            _ => return Err(invalid("unsupported block representation")),
        };

        if read_u32(&mut input)? != crc32fast::hash(decoded) {
            return Err(invalid("block checksum mismatch"));
        }
        stats.add_block(len, payload_len, kind[0])?;
        stream_checksum.update(decoded);
        output.write_all(decoded)?;
    }

    if read_u32(&mut input)? != stream_checksum.finalize() {
        return Err(invalid("archive checksum mismatch"));
    }
    if fill(&mut input, &mut [0])? != 0 {
        return Err(invalid("trailing bytes after archive end"));
    }
    output.flush()?;
    Ok(stats)
}

/// Validate the complete archive and return statistics without retaining output.
pub fn verify(input: impl Read, max_output_bytes: u64) -> io::Result<Stats> {
    decompress(input, io::sink(), max_output_bytes)
}

impl Stats {
    fn add_block(&mut self, len: usize, payload_len: usize, kind: u8) -> io::Result<()> {
        self.original_bytes = checked_add(self.original_bytes, len as u64)?;
        self.archive_bytes = checked_add(self.archive_bytes, FRAMING_BYTES + payload_len as u64)?;
        match kind {
            LITERAL => self.literal_blocks += 1,
            SCOPE => self.scope_blocks += 1,
            _ => unreachable!("block representation already validated"),
        }
        Ok(())
    }
}

fn fill(input: &mut impl Read, mut destination: &mut [u8]) -> io::Result<usize> {
    let capacity = destination.len();
    while !destination.is_empty() {
        match input.read(destination) {
            Ok(0) => break,
            Ok(n) => destination = &mut destination[n..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(capacity - destination.len())
}

fn read_u32(input: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn checked_add(total: u64, extra: u64) -> io::Result<u64> {
    total
        .checked_add(extra)
        .ok_or_else(|| invalid("archive size exceeds the format accounting range"))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
