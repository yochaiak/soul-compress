//! Archive version 3: independent frames coded by a fast learned model.
//!
//! The model predicts half a byte at a time, sixteen values at once, and
//! learns from every one of them. Frames do not depend on each other, so
//! several threads can work on one archive. `docs/FORMAT.md` specifies the
//! bytes and the model exactly.

mod branches;
mod choice;
mod coder;
mod contexts;
mod machine;
mod model;
mod plan;
mod profiles;
mod tables;
mod vector;
mod workers;

use crate::{checked_add, fill, invalid, read_u32};
use branches::Transform;
use coder::{read_varint, write_varint};
use crc32fast::Hasher;
use machine::{Memory, Size};
use plan::Plan;
use std::io::{self, Read, Write};

pub(crate) const MAGIC: &[u8; 8] = b"SOULCMP\x03";
const MODEL: u8 = 1;
const HEADER_BYTES: u64 = 10;

const STORED: u8 = 1;
const LAST: u8 = 1 << 1;
const LARGE: u8 = 1 << 2;
const TRANSFORM_SHIFT: u32 = 4;

const FRAME_LOGS: std::ops::RangeInclusive<u8> = 16..=24;

/// Spare room that lets `read_to_end` find the end without a larger buffer.
/// Buffers that grow step by step leave several times their size behind in
/// some allocators, so every large one is reserved once.
const SPARE_BYTES: usize = 32;

/// Encoder settings for a version 3 archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// 1 for the small and fast model, 2 for the large one.
    pub level: u8,
    /// Base-two logarithm of the decoded frame size, from 16 through 24.
    pub frame_log: u8,
    /// Number of frames to work on at once, which does not change the archive.
    pub threads: usize,
}

impl Options {
    pub const MAX_LEVEL: u8 = 2;
}

impl Default for Options {
    fn default() -> Self {
        Options {
            level: 1,
            frame_log: 23,
            threads: 1,
        }
    }
}

/// Complete accounting for an encoded or validated version 3 archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub original_bytes: u64,
    pub archive_bytes: u64,
    pub coded_frames: u64,
    pub stored_frames: u64,
    /// Bytes of model tables that a decoder needs for each thread.
    pub model_bytes: u64,
}

/// A frame that is ready to be written.
struct Coded {
    head: Vec<u8>,
    body: Vec<u8>,
    /// Checksum of the decoded bytes.
    checksum: Hasher,
    len: usize,
    size: Option<Size>,
}

/// Write a deterministic version 3 archive, returning its complete size.
pub fn compress(
    mut input: impl Read,
    mut output: impl Write,
    options: Options,
) -> io::Result<Stats> {
    let size = match options.level {
        1 => Size::Small,
        2 => Size::Large,
        _ => return Err(unsupported()),
    };
    if !FRAME_LOGS.contains(&options.frame_log) {
        return Err(unsupported());
    }
    let frame_bytes = 1usize << options.frame_log;
    let header = [MODEL, options.frame_log];
    output.write_all(MAGIC)?;
    output.write_all(&header)?;
    let mut checksum = checksum_of_header(header);
    let mut stats = Stats {
        archive_bytes: HEADER_BYTES,
        ..Stats::default()
    };

    // Reading one frame ahead identifies the last frame without an end marker.
    let mut following = Some(read_frame(&mut input, frame_bytes)?);
    workers::in_order(
        options.threads,
        || {
            let Some(frame) = following.take() else {
                return Ok(None);
            };
            if frame.len() == frame_bytes {
                following = Some(read_frame(&mut input, frame_bytes)?).filter(|x| !x.is_empty());
            }
            Ok(Some((frame, following.is_none())))
        },
        |memory: &mut Memory, (frame, last)| encode_frame(frame, last, size, memory),
        |coded| {
            checksum.update(&coded.head);
            checksum.combine(&coded.checksum);
            output.write_all(&coded.head)?;
            output.write_all(&coded.body)?;
            output.write_all(&checksum.clone().finalize().to_le_bytes())?;
            stats.add(
                coded.len,
                coded.head.len() + coded.body.len() + 4,
                coded.size,
            )
        },
    )?;
    output.flush()?;
    Ok(stats)
}

fn read_frame(input: &mut impl Read, frame_bytes: usize) -> io::Result<Vec<u8>> {
    let mut frame = Vec::with_capacity(frame_bytes + SPARE_BYTES);
    input.take(frame_bytes as u64).read_to_end(&mut frame)?;
    Ok(frame)
}

fn encode_frame(mut frame: Vec<u8>, last: bool, size: Size, memory: &mut Memory) -> Coded {
    let len = frame.len();
    let mut checksum = Hasher::new();
    checksum.update(&frame);
    let mut flags = if last { LAST } else { 0 };
    let mut fields = Vec::new();
    if last {
        write_varint(&mut fields, len);
    }

    let mut body = Vec::with_capacity(len + len / 8 + 1024);
    let mut coded = false;
    if let Some(choice) = choice::choose(&frame, size, memory) {
        choice.transform.apply(&mut frame, 0);
        machine::encode(&choice.plan, memory, &choice.stored, &frame, &mut body);
        coded = body.len() < len;
        if coded {
            flags |= (choice.transform as u8) << TRANSFORM_SHIFT;
            if size == Size::Large {
                flags |= LARGE;
            }
            choice.plan.write(&mut fields);
            write_varint(&mut fields, body.len());
        } else {
            choice.transform.undo(&mut frame);
        }
    }
    if !coded {
        flags |= STORED;
        body = frame;
    }
    let mut head = vec![flags];
    head.extend(fields);
    Coded {
        head,
        body,
        checksum,
        len,
        size: coded.then_some(size),
    }
}

/// A frame that has been read but not decoded.
struct Head {
    last: bool,
    len: usize,
    /// Model, transform and choices of a coded frame.
    choice: Option<(Size, Transform, Plan)>,
    body_len: usize,
    /// The bytes it was read from.
    bytes: Vec<u8>,
}

/// Decode everything after the signature, writing each frame once its checksum matches.
pub(crate) fn decompress(
    mut input: impl Read,
    mut output: impl Write,
    max_output_bytes: u64,
    threads: usize,
) -> io::Result<Stats> {
    let mut header = [0; 2];
    input.read_exact(&mut header)?;
    let [model, frame_log] = header;
    if model != MODEL || !FRAME_LOGS.contains(&frame_log) {
        return Err(invalid("unsupported model or frame size"));
    }
    let frame_bytes = 1usize << frame_log;
    let mut checksum = checksum_of_header(header);
    let mut stats = Stats {
        archive_bytes: HEADER_BYTES,
        ..Stats::default()
    };
    let mut announced = 0u64;
    let mut last = false;
    workers::in_order(
        threads,
        || {
            if last {
                return if fill(&mut input, &mut [0])? == 0 {
                    Ok(None)
                } else {
                    Err(invalid("trailing bytes after archive end"))
                };
            }
            let head = Head::read(&mut input, frame_bytes, announced == 0)?;
            if head.len as u64 > max_output_bytes - announced {
                return Err(invalid("archive exceeds the output limit"));
            }
            announced += head.len as u64;
            last = head.last;
            let mut body = Vec::with_capacity(head.body_len + SPARE_BYTES);
            (&mut input)
                .take(head.body_len as u64)
                .read_to_end(&mut body)?;
            if body.len() != head.body_len {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let expected = read_u32(&mut input)?;
            Ok(Some((head, body, expected)))
        },
        |memory: &mut Memory, (head, body, expected)| {
            let frame = match &head.choice {
                None => Some(body),
                Some((_, transform, plan)) => {
                    let mut frame = vec![0; head.len];
                    machine::decode(plan, memory, &body, &mut frame).map(|()| {
                        transform.undo(&mut frame);
                        frame
                    })
                }
            };
            let mut checksum = Hasher::new();
            checksum.update(frame.as_deref().unwrap_or_default());
            (head, frame, checksum, expected)
        },
        |(head, frame, decoded, expected)| {
            let frame = frame.ok_or_else(|| invalid("damaged frame"))?;
            checksum.update(&head.bytes);
            checksum.combine(&decoded);
            if checksum.clone().finalize() != expected {
                return Err(invalid("frame checksum mismatch"));
            }
            let size = head.choice.map(|(size, ..)| size);
            stats.add(head.len, head.bytes.len() + head.body_len + 4, size)?;
            output.write_all(&frame)
        },
    )?;
    output.flush()?;
    Ok(stats)
}

/// Each frame's checksum covers everything before it: the header, and the head
/// and the decoded bytes of every frame. A damaged byte cannot go unnoticed.
fn checksum_of_header(parameters: [u8; 2]) -> Hasher {
    let mut checksum = Hasher::new();
    checksum.update(MAGIC);
    checksum.update(&parameters);
    checksum
}

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "unsupported level or frame size",
    )
}

impl Stats {
    fn add(&mut self, original: usize, archive: usize, size: Option<Size>) -> io::Result<()> {
        self.original_bytes = checked_add(self.original_bytes, original as u64)?;
        self.archive_bytes = checked_add(self.archive_bytes, archive as u64)?;
        match size {
            Some(size) => {
                self.coded_frames += 1;
                self.model_bytes = self.model_bytes.max(size.table_bytes());
            }
            None => self.stored_frames += 1,
        }
        Ok(())
    }
}

impl Head {
    fn read(input: &mut impl Read, frame_bytes: usize, first: bool) -> io::Result<Self> {
        let mut input = Recorder {
            input,
            bytes: Vec::new(),
        };
        let mut flags = [0];
        input.read_exact(&mut flags)?;
        let [flags] = flags;
        let (stored, last) = (flags & STORED != 0, flags & LAST != 0);
        let len = if last {
            read_varint(&mut input)?
        } else {
            frame_bytes
        };
        // Only the empty stream has an empty frame, and it has one spelling.
        let empty = len == 0 && !(first && stored);
        if len > frame_bytes || empty || stored && flags & !LAST != STORED {
            return Err(invalid("noncanonical frame"));
        }
        let (choice, body_len) = if stored {
            (None, len)
        } else {
            let transform = match flags >> TRANSFORM_SHIFT {
                0 => Transform::None,
                1 => Transform::X86,
                2 => Transform::Arm64,
                _ => return Err(invalid("unknown transform")),
            };
            if flags >> 3 & 1 != 0 {
                return Err(invalid("noncanonical frame"));
            }
            let size = if flags & LARGE == 0 {
                Size::Small
            } else {
                Size::Large
            };
            let plan = Plan::read(size, &mut input)?;
            let body_len = read_varint(&mut input)?;
            if body_len >= len {
                return Err(invalid("noncanonical frame"));
            }
            (Some((size, transform, plan)), body_len)
        };
        Ok(Head {
            last,
            len,
            choice,
            body_len,
            bytes: input.bytes,
        })
    }
}

/// Keeps a copy of everything that is read through it.
struct Recorder<R> {
    input: R,
    bytes: Vec<u8>,
}

impl<R: Read> Read for Recorder<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buffer)?;
        self.bytes.extend(&buffer[..count]);
        Ok(count)
    }
}
