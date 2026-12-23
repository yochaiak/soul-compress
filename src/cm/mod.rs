//! Archive version 2: adaptive frames coded by an online-learned model.
//!
//! The decoder repeats every prediction and every update of the encoder, so the
//! archive carries no trained parameters. `docs/FORMAT.md` specifies the bytes
//! and the model exactly.

mod coder;
mod contexts;
mod matching;
mod model;
mod numeric;
mod plan;
mod tables;

use crate::{checked_add, fill, invalid, read_u32};
use coder::{Decoder, Encoder};
use crc32fast::Hasher;
use model::{Mode, Model, Shape};
use std::io::{self, Read, Write};

pub(crate) const MAGIC: &[u8; 8] = b"SOULCMP\x02";
const MODEL: u8 = 1;
const HEADER_BYTES: u64 = 11;

const STORED: u8 = 1 << 2;
const LAST: u8 = 1 << 3;
const BIG_ENDIAN: u8 = 1 << 6;

const FRAME_LOGS: std::ops::RangeInclusive<u8> = 8..=20;

/// Encoder settings for a version 2 archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Memory level from 1 through [`Options::MAX_LEVEL`]. Each step doubles the model tables.
    pub level: u8,
    /// Base-two logarithm of the decoded frame size, from 8 through 20.
    pub frame_log: u8,
    /// Expected input length. A small input then receives smaller tables; a wrong
    /// value costs compression but never correctness.
    pub input_bytes: Option<u64>,
}

impl Options {
    pub const MAX_LEVEL: u8 = 4;
}

impl Default for Options {
    fn default() -> Self {
        Options {
            level: Options::MAX_LEVEL,
            frame_log: *FRAME_LOGS.end(),
            input_bytes: None,
        }
    }
}

/// Complete accounting for an encoded or validated version 2 archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub original_bytes: u64,
    pub archive_bytes: u64,
    pub coded_frames: u64,
    pub stored_frames: u64,
    /// Bytes of model tables that the header requires from a decoder.
    pub model_bytes: u64,
}

/// Write a deterministic version 2 archive, returning its complete size.
pub fn compress(
    mut input: impl Read,
    mut output: impl Write,
    options: Options,
) -> io::Result<Stats> {
    if !(1..=Options::MAX_LEVEL).contains(&options.level)
        || !FRAME_LOGS.contains(&options.frame_log)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported context-mixing level or frame size",
        ));
    }
    let memory = model::memory_exponent(options.level, options.input_bytes);
    let frame_bytes = 1usize << options.frame_log;

    let header = [MODEL, memory, options.frame_log];
    output.write_all(MAGIC)?;
    output.write_all(&header)?;
    let mut checksum = checksum_of_header(&header);
    let mut stats = Stats {
        archive_bytes: HEADER_BYTES,
        model_bytes: model::table_bytes(memory),
        ..Stats::default()
    };

    let mut model = Model::new(memory);
    let mut frame = vec![0; frame_bytes];
    let mut following = vec![0; frame_bytes];
    let mut len = fill(&mut input, &mut frame)?;
    let mut shape = Shape::default();
    let mut payload = Vec::new();
    let mut head = Vec::new();
    loop {
        // Reading one frame ahead identifies the last frame without an end marker.
        let next_len = if len == frame_bytes {
            fill(&mut input, &mut following)?
        } else {
            0
        };
        let last = next_len == 0;
        let source = &frame[..len];

        shape = plan::choose(source, shape);
        model.begin(shape);
        payload.clear();
        let mut encoder = Encoder::new(&mut payload);
        for &byte in source {
            let mut bits = Bits::of(byte);
            model.code(|probability| {
                let bit = bits.take();
                encoder.encode(bit, probability);
                bit
            });
        }
        encoder.finish();
        let stored = payload.len() >= source.len();
        let body = if stored { source } else { &payload };

        head.clear();
        write_head(&mut head, shape, stored, last.then_some(len), body.len());
        checksum.update(&head);
        checksum.update(source);
        output.write_all(&head)?;
        output.write_all(body)?;
        output.write_all(&checksum.clone().finalize().to_le_bytes())?;
        stats.add(len, head.len() + body.len() + 4, stored)?;

        if last {
            break;
        }
        std::mem::swap(&mut frame, &mut following);
        len = next_len;
    }
    output.flush()?;
    Ok(stats)
}

/// Decode everything after the signature, writing each frame once its checksum matches.
pub(crate) fn decompress(
    mut input: impl Read,
    mut output: impl Write,
    max_output_bytes: u64,
) -> io::Result<Stats> {
    let mut header = [0; 3];
    input.read_exact(&mut header)?;
    let [kind, memory, frame_log] = header;
    if kind != MODEL
        || !model::MEMORY_EXPONENTS.contains(&memory)
        || !FRAME_LOGS.contains(&frame_log)
    {
        return Err(invalid("unsupported context-mixing parameters"));
    }
    let frame_bytes = 1usize << frame_log;
    let mut stats = Stats {
        archive_bytes: HEADER_BYTES,
        model_bytes: model::table_bytes(memory),
        ..Stats::default()
    };

    let mut model = None;
    let mut frame = Vec::new();
    let mut payload = Vec::new();
    let mut checksum = checksum_of_header(&header);
    loop {
        let head = Head::read(&mut input, frame_bytes, stats.original_bytes == 0)?;
        if head.len as u64 > max_output_bytes - stats.original_bytes {
            return Err(invalid("archive exceeds the output limit"));
        }
        // Tables are allocated only after a plausible frame has been seen.
        let model = model.get_or_insert_with(|| Model::new(memory));
        model.begin(head.shape);
        frame.clear();
        payload.clear();
        let body = if head.stored {
            &mut frame
        } else {
            &mut payload
        };
        let body_bytes = head.payload_len.unwrap_or(head.len);
        if (&mut input).take(body_bytes as u64).read_to_end(body)? != body_bytes {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if head.stored {
            for &byte in &frame {
                let mut bits = Bits::of(byte);
                model.code(|_| bits.take());
            }
        } else {
            let mut decoder = Decoder::new(&payload);
            for _ in 0..head.len {
                frame.push(model.code(|probability| decoder.decode(probability)));
            }
            if !decoder.is_canonical() {
                return Err(invalid("noncanonical context-mixing payload"));
            }
        }

        checksum.update(&head.bytes);
        checksum.update(&frame);
        if read_u32(&mut input)? != checksum.clone().finalize() {
            return Err(invalid("frame checksum mismatch"));
        }
        stats.add(head.len, head.bytes.len() + body_bytes + 4, head.stored)?;
        output.write_all(&frame)?;
        if head.last {
            break;
        }
    }
    if fill(&mut input, &mut [0])? != 0 {
        return Err(invalid("trailing bytes after archive end"));
    }
    output.flush()?;
    Ok(stats)
}

/// Each frame's checksum covers everything before it: the header, and the head
/// and the decoded bytes of every frame. A damaged byte cannot go unnoticed.
fn checksum_of_header(parameters: &[u8; 3]) -> Hasher {
    let mut checksum = Hasher::new();
    checksum.update(MAGIC);
    checksum.update(parameters);
    checksum
}

/// The bits of a byte, most significant first.
struct Bits(u8);

impl Bits {
    fn of(byte: u8) -> Self {
        Bits(byte)
    }

    #[inline(always)]
    fn take(&mut self) -> bool {
        let bit = self.0 >> 7 == 1;
        self.0 <<= 1;
        bit
    }
}

impl Stats {
    fn add(&mut self, original: usize, archive: usize, stored: bool) -> io::Result<()> {
        self.original_bytes = checked_add(self.original_bytes, original as u64)?;
        self.archive_bytes = checked_add(self.archive_bytes, archive as u64)?;
        if stored {
            self.stored_frames += 1;
        } else {
            self.coded_frames += 1;
        }
        Ok(())
    }
}

fn write_head(
    head: &mut Vec<u8>,
    shape: Shape,
    stored: bool,
    last_len: Option<usize>,
    payload_len: usize,
) {
    let mut flags = shape.mode as u8 | (shape.width_log as u8) << 4;
    if stored {
        flags |= STORED;
    }
    if last_len.is_some() {
        flags |= LAST;
    }
    if shape.big_endian {
        flags |= BIG_ENDIAN;
    }
    head.push(flags);
    if let Some(len) = last_len {
        write_varint(head, len);
    }
    if shape.mode == Mode::Record {
        head.push(shape.item as u8);
        write_varint(head, shape.row);
    }
    if !stored {
        write_varint(head, payload_len);
    }
}

struct Head {
    shape: Shape,
    stored: bool,
    last: bool,
    len: usize,
    payload_len: Option<usize>,
    /// The bytes it was read from.
    bytes: Vec<u8>,
}

impl Head {
    fn read(input: &mut impl Read, frame_bytes: usize, first: bool) -> io::Result<Self> {
        let mut bytes = Vec::with_capacity(11);
        let flags = read_byte(input, &mut bytes)?;
        let (stored, last) = (flags & STORED != 0, flags & LAST != 0);
        let mut shape = Shape {
            mode: Mode::from_code(flags & 3).ok_or_else(|| invalid("unknown context set"))?,
            width_log: u32::from(flags >> 4 & 3),
            big_endian: flags & BIG_ENDIAN != 0,
            ..Shape::default()
        };
        let len = if last {
            read_varint(input, &mut bytes)?
        } else {
            frame_bytes
        };
        // Only the empty stream has an empty frame, and it has one spelling.
        let empty = len == 0 && !(first && flags == STORED | LAST);
        if flags >> 7 != 0 || len > frame_bytes || empty {
            return Err(invalid("noncanonical frame"));
        }
        if shape.mode == Mode::Record {
            shape.item = usize::from(read_byte(input, &mut bytes)?);
            shape.row = read_varint(input, &mut bytes)?;
        }
        if !shape.is_valid() {
            return Err(invalid("invalid record structure"));
        }
        let payload_len = if stored {
            None
        } else {
            let payload_len = read_varint(input, &mut bytes)?;
            if payload_len >= len {
                return Err(invalid("noncanonical frame"));
            }
            Some(payload_len)
        };
        Ok(Head {
            shape,
            stored,
            last,
            len,
            payload_len,
            bytes,
        })
    }
}

/// Seven bits per byte, least significant group first, in at most three bytes.
fn write_varint(output: &mut Vec<u8>, mut value: usize) {
    while value > 127 {
        output.push(value as u8 | 128);
        value >>= 7;
    }
    output.push(value as u8);
}

/// Read one byte and record it.
fn read_byte(input: &mut impl Read, bytes: &mut Vec<u8>) -> io::Result<u8> {
    let mut byte = [0];
    input.read_exact(&mut byte)?;
    bytes.extend(byte);
    Ok(byte[0])
}

fn read_varint(input: &mut impl Read, bytes: &mut Vec<u8>) -> io::Result<usize> {
    let mut value = 0;
    for shift in [0, 7, 14] {
        let byte = read_byte(input, bytes)?;
        value |= usize::from(byte & 127) << shift;
        if byte < 128 {
            // A zero final group would be a second spelling of the same number.
            if byte == 0 && shift > 0 {
                break;
            }
            return Ok(value);
        }
    }
    Err(invalid("noncanonical integer"))
}
