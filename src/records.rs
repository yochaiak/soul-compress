//! Statistics that reveal the lengths of records in data.
//!
//! They use integers only, which keeps the choices of the encoders, and thus
//! their archives, identical on every platform.

use std::cmp::Reverse;

const MAX_ITEM: usize = 32;
const MAX_ROW: usize = 8_192;
const MIN_ROW: usize = 5;

/// Plausible item lengths and row lengths, most promising first, from
/// statistics of so many bytes. The first look at row lengths takes one part
/// in `sparse` of them.
pub(crate) fn lags(frame: &[u8], bytes: usize, sparse: usize) -> (Vec<usize>, Vec<usize>) {
    if frame.len() < 1024 {
        return (Vec::new(), Vec::new());
    }
    let longest = (frame.len() / 4).min(MAX_ROW);
    let sample = &frame[..frame.len().min(bytes + longest)];

    let mut items: Vec<_> = (1..=MAX_ITEM).map(|lag| (cost(sample, lag), lag)).collect();
    let single = items[0].0;
    items.retain(|&(cost, lag)| lag > 1 && cost < single - single / 200);
    items.sort_unstable();

    let mut rows: Vec<_> = (MIN_ROW..=longest)
        .map(|lag| (Reverse(similarity(sample, lag, sparse)), lag))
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
fn similarity(sample: &[u8], lag: usize, sparse: usize) -> u64 {
    let (later, earlier) = (&sample[lag..], &sample[..sample.len() - lag]);
    let mut looked = 0;
    let close: u64 = later
        .chunks(4096)
        .zip(earlier.chunks(4096))
        .step_by(sparse)
        .map(|(later, earlier)| {
            looked += later.len() as u64;
            let close: u32 = later
                .iter()
                .zip(earlier)
                .map(|(a, b)| u32::from(a.wrapping_sub(*b).wrapping_add(2) < 5))
                .sum();
            u64::from(close)
        })
        .sum();
    (close << 16) / looked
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
    use super::{lags, log2};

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
        let (items, rows) = lags(&table, 65_536, 1);
        assert!(items.contains(&12));
        assert!(rows[0] % 12 == 0);
        assert_eq!(lags(&[7; 100], 65_536, 1), (Vec::new(), Vec::new()));
    }
}
