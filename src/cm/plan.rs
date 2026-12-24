//! Encoder-side choice of each frame's context set and record structure.
//!
//! The decoder reads the choice from the frame header, so this analysis is not
//! part of the format. It uses integers only, which keeps archives identical
//! on every platform.

use super::coder::Encoder;
use super::model::{Mode, Model, Shape};
use super::Bits;
use crate::records::lags;

const SAMPLE_BYTES: usize = 32_768;
/// Bytes whose statistics reveal the lengths of records.
const STATISTICS_BYTES: usize = 65_536;

/// Share of the best cost, in 1/1000, that a more elaborate choice must save.
const SET_MARGIN: usize = 10;
const STRUCTURE_MARGIN: usize = 5;

/// Pick the structure whose trial encoding of a sample is shortest.
pub(super) fn choose(frame: &[u8], previous: Shape) -> Shape {
    let sample = middle(frame, SAMPLE_BYTES);
    let mut best = Trial::new(sample, Shape::default());
    best.consider(
        Shape {
            mode: Mode::Binary,
            ..Shape::default()
        },
        SET_MARGIN,
    );

    let plain = Shape {
        mode: Mode::Record,
        ..Shape::default()
    };
    let mut record = Trial::new(sample, plain);
    if previous.mode == Mode::Record && previous != plain {
        record.consider(previous, STRUCTURE_MARGIN);
    }
    let (items, rows) = lags(frame, STATISTICS_BYTES, 1);
    for &item in items.iter().take(2) {
        record.consider(Shape { item, ..plain }, STRUCTURE_MARGIN);
    }
    let base = record.shape;
    for width_log in 1..=Shape::MAX_WIDTH_LOG {
        let width = 1 << width_log;
        let item = if base.item.is_multiple_of(width) {
            base.item
        } else if base.item.is_multiple_of(2) {
            2 * base.item
        } else {
            width * base.item
        };
        if item <= Shape::MAX_ITEM {
            for big_endian in [false, true] {
                let shape = Shape {
                    item,
                    width_log,
                    big_endian,
                    ..base
                };
                record.consider(shape, STRUCTURE_MARGIN);
            }
        }
    }
    let base = record.shape;
    for &row in rows.iter().take(3) {
        record.consider(Shape { row, ..base }, STRUCTURE_MARGIN);
    }

    if record.bytes + best.bytes * SET_MARGIN / 1000 < best.bytes {
        record.shape
    } else {
        best.shape
    }
}

struct Trial<'a> {
    sample: &'a [u8],
    shape: Shape,
    bytes: usize,
}

impl<'a> Trial<'a> {
    fn new(sample: &'a [u8], shape: Shape) -> Self {
        let bytes = trial_bytes(sample, shape, usize::MAX).unwrap_or(usize::MAX);
        Trial {
            sample,
            shape,
            bytes,
        }
    }

    fn consider(&mut self, shape: Shape, margin: usize) {
        let limit = self.bytes - self.bytes * margin / 1000;
        if let Some(bytes) = trial_bytes(self.sample, shape, limit) {
            (self.shape, self.bytes) = (shape, bytes);
        }
    }
}

/// Encoded size of the sample under one structure, or nothing once it reaches the limit.
fn trial_bytes(sample: &[u8], shape: Shape, limit: usize) -> Option<usize> {
    let mut model = Model::for_trial();
    model.begin(shape);
    let mut output = Vec::new();
    let mut encoder = Encoder::new(&mut output);
    for &byte in sample {
        if encoder.written() >= limit {
            return None;
        }
        let mut bits = Bits::of(byte);
        model.code(|probability| {
            let bit = bits.take();
            encoder.encode(bit, probability);
            bit
        });
    }
    Some(encoder.written()).filter(|&bytes| bytes < limit)
}

/// A centred slice that starts on a multiple of 64 bytes.
fn middle(frame: &[u8], len: usize) -> &[u8] {
    if frame.len() <= len {
        return frame;
    }
    let start = ((frame.len() - len) / 2) & !63;
    &frame[start..start + len]
}

#[cfg(test)]
mod tests {
    use super::choose;
    use crate::cm::model::{Mode, Shape};

    #[test]
    fn a_table_of_numbers_is_a_record_frame() {
        let mut table = Vec::new();
        for index in 0..4_000u32 {
            table.extend_from_slice(&(100_000 + index * 3).to_le_bytes());
            table.extend_from_slice(&(index * index % 977).to_le_bytes());
            table.extend_from_slice(b"ok\0\0");
        }
        assert_eq!(choose(&table, Shape::default()).mode, Mode::Record);
    }

    #[test]
    fn short_and_uniform_frames_have_a_plan() {
        for frame in [&[][..], &[1][..], &[0; 5_000][..]] {
            assert!(choose(frame, Shape::default()).is_valid());
        }
    }
}
