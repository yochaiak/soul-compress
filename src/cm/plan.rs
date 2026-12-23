//! Encoder-side choice of each frame's context set and record structure.
//!
//! The decoder reads the choice from the frame header, so this analysis is not
//! part of the format. It uses integers only, which keeps archives identical
//! on every platform.

use super::coder::Encoder;
use super::model::{Mode, Model, Shape};
use super::Bits;
use std::cmp::Reverse;

const SAMPLE_BYTES: usize = 32_768;
const STATISTICS_BYTES: usize = 65_536;
const MAX_ROW: usize = 8_192;
const MIN_ROW: usize = 5;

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
    let (items, rows) = lags(frame);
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

/// Plausible item lengths and row lengths, most promising first.
fn lags(frame: &[u8]) -> (Vec<usize>, Vec<usize>) {
    if frame.len() < 1024 {
        return (Vec::new(), Vec::new());
    }
    let longest = (frame.len() / 4).min(MAX_ROW);
    let sample = &frame[..frame.len().min(STATISTICS_BYTES + longest)];

    let mut items: Vec<_> = (1..=Shape::MAX_ITEM)
        .map(|lag| (cost(sample, lag), lag))
        .collect();
    let single = items[0].0;
    items.retain(|&(cost, lag)| lag > 1 && cost < single - single / 200);
    items.sort_unstable();

    let mut rows: Vec<_> = (MIN_ROW..=longest)
        .map(|lag| (Reverse(similarity(sample, lag)), lag))
        .collect();
    rows.sort_unstable();
    let mut rows: Vec<_> = rows[..rows.len().min(24)]
        .iter()
        .map(|&(_, lag)| (cost(sample, lag), lag))
        .collect();
    rows.sort_unstable();
    let lengths = |ranked: Vec<(u64, usize)>| ranked.into_iter().map(|(_, lag)| lag).collect();
    (lengths(items), lengths(rows))
}

/// Share of bytes within two of the byte one lag earlier, in 1/65536.
fn similarity(sample: &[u8], lag: usize) -> u64 {
    let (later, earlier) = (&sample[lag..], &sample[..sample.len() - lag]);
    let close: u64 = later
        .chunks(4096)
        .zip(earlier.chunks(4096))
        .map(|(later, earlier)| {
            let close: u32 = later
                .iter()
                .zip(earlier)
                .map(|(a, b)| u32::from(a.wrapping_sub(*b).wrapping_add(2) < 5))
                .sum();
            u64::from(close)
        })
        .sum();
    (close << 16) / later.len() as u64
}

/// Average bits per byte, in 1/65536, given the byte one lag earlier. The
/// better of two simple codes: adaptive conditional counts, and differences.
fn cost(sample: &[u8], lag: usize) -> u64 {
    let mut differences = [0u32; 256];
    let mut joint = vec![0u16; 65_536];
    let mut seen = [0u32; 256];
    let mut single = [1u32; 256];
    let mut conditional = 0;
    for (total, (&earlier, &later)) in (256u64..).zip(sample.iter().zip(&sample[lag..])) {
        differences[usize::from(later.wrapping_sub(earlier))] += 1;
        let pair = usize::from(earlier) << 8 | usize::from(later);
        let backoff = (u64::from(single[usize::from(later)]) << 17) / total;
        let share = (u64::from(joint[pair]) << 16) + backoff;
        let whole = (u64::from(seen[usize::from(earlier)]) + 2) << 16;
        conditional += log2(whole) - log2(share);
        joint[pair] = joint[pair].saturating_add(1);
        seen[usize::from(earlier)] += 1;
        single[usize::from(later)] += 1;
    }
    let count = (sample.len() - lag) as u64;
    let difference: u64 = differences
        .iter()
        .filter(|&&occurrences| occurrences > 0)
        .map(|&occurrences| u64::from(occurrences) * (log2(count) - log2(u64::from(occurrences))))
        .sum();
    conditional.min(difference) / count
}

/// Base-two logarithm of a positive integer in 1/65536, within 0.01.
fn log2(value: u64) -> u64 {
    let exponent = u64::from(value.ilog2());
    let mantissa = value << (63 - exponent) >> 47 & 0xffff;
    let bow = (((mantissa * (65_536 - mantissa)) >> 16) * 22_100) >> 16;
    (exponent << 16) + mantissa + bow
}

#[cfg(test)]
mod tests {
    use super::{choose, lags, log2};
    use crate::cm::model::{Mode, Shape};

    #[test]
    fn fixed_point_logarithm_is_close_and_exact_at_powers() {
        for exponent in 0..64 {
            assert_eq!(log2(1 << exponent), exponent << 16);
        }
        for value in 1..5_000u64 {
            let error = log2(value) as f64 / 65_536.0 - (value as f64).log2();
            assert!(error.abs() < 0.01, "{value}: {error}");
        }
    }

    #[test]
    fn a_table_of_numbers_reveals_its_row_length() {
        let mut table = Vec::new();
        for index in 0..4_000u32 {
            table.extend_from_slice(&(100_000 + index * 3).to_le_bytes());
            table.extend_from_slice(&(index * index % 977).to_le_bytes());
            table.extend_from_slice(b"ok\0\0");
        }
        let (items, rows) = lags(&table);
        assert!(items.contains(&12));
        assert!(rows[0] % 12 == 0);
        assert_eq!(choose(&table, Shape::default()).mode, Mode::Record);
    }

    #[test]
    fn short_and_uniform_frames_need_no_statistics() {
        assert_eq!(lags(&[7; 100]), (Vec::new(), Vec::new()));
        for frame in [&[][..], &[1][..], &[0; 5_000][..]] {
            assert!(choose(frame, Shape::default()).is_valid());
        }
    }
}
