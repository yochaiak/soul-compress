//! The arithmetic of the fast model on groups of sixteen symbols.
//!
//! Two implementations return identical results: plain integer code for every
//! platform, and NEON for 64-bit ARM. `docs/FORMAT.md` defines the operations.

/// Fraction bits of the cumulative starts: every distribution sums to 2^15.
pub(super) const TOTAL_BITS: u32 = 15;
/// Bits that identify a slot, three in each byte of a repeated 32-bit word.
pub(super) const TAG_MASK: u32 = 0xe0e0_e0e0;

pub(super) mod portable {
    use super::{TAG_MASK, TOTAL_BITS};
    use std::array::from_fn;

    /// One byte per symbol.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    pub struct Bytes([u8; 16]);

    /// One 16-bit number for each of eight inputs.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    pub struct Words([i16; 8]);

    /// One 16-bit number per symbol.
    #[derive(Clone, Copy)]
    #[repr(C, align(32))]
    pub struct Row([i16; 16]);

    #[inline]
    pub fn bytes(values: [u8; 16]) -> Bytes {
        Bytes(values)
    }

    #[inline]
    pub fn words(values: [i16; 8]) -> Words {
        Words(values)
    }

    #[inline]
    pub fn row(values: [i16; 16]) -> Row {
        Row(values)
    }

    /// The tag of a context, repeated for every group of four symbols.
    #[inline]
    pub fn tag(value: u32) -> Bytes {
        let value = value.to_le_bytes();
        Bytes(from_fn(|i| value[i % 4]))
    }

    /// The states in a slot, or zeros if the slot belongs to another context.
    #[inline]
    pub fn states(slot: Bytes, tag: Bytes) -> Bytes {
        let difference: [u8; 16] = from_fn(|i| slot.0[i] ^ tag.0[i]);
        let mask = TAG_MASK.to_le_bytes();
        let mut states = [0; 16];
        for (states, difference) in states.chunks_exact_mut(4).zip(difference.chunks_exact(4)) {
            let foreign = (0..4).any(|i| difference[i] & mask[i] != 0);
            for (state, &difference) in states.iter_mut().zip(difference) {
                *state = if foreign { 0 } else { difference };
            }
        }
        Bytes(states)
    }

    /// Entries of a table of 32 bytes; the indices are below 32.
    #[inline]
    pub fn lookup(table: &[Bytes; 2], index: Bytes) -> Bytes {
        Bytes(
            index
                .0
                .map(|i| table[usize::from(i >> 4 & 1)].0[usize::from(i & 15)]),
        )
    }

    /// `value` where `mask` is set, and zero elsewhere.
    #[inline]
    pub fn masked(mask: Bytes, value: i8) -> Bytes {
        Bytes(mask.0.map(|m| m & value as u8))
    }

    #[inline]
    pub fn choose(mask: Bytes, a: Bytes, b: Bytes) -> Bytes {
        Bytes(from_fn(|i| a.0[i] & mask.0[i] | b.0[i] & !mask.0[i]))
    }

    #[inline]
    pub fn or(a: Bytes, b: Bytes) -> Bytes {
        Bytes(from_fn(|i| a.0[i] | b.0[i]))
    }

    /// Saturating sum.
    #[inline]
    pub fn add(a: Words, b: Words) -> Words {
        Words(from_fn(|i| a.0[i].saturating_add(b.0[i])))
    }

    #[inline]
    pub fn add_row(a: Row, b: Row) -> Row {
        Row(from_fn(|i| a.0[i].saturating_add(b.0[i])))
    }

    /// `sum` plus an eighth of `row`, rounded down.
    #[inline]
    pub fn add_eighth(sum: Row, row: Row) -> Row {
        Row(from_fn(|i| sum.0[i].wrapping_add(row.0[i] >> 3)))
    }

    /// `sum` plus evidence times the weight in one lane.
    #[inline]
    pub fn add_product<const LANE: i32>(sum: Row, evidence: Bytes, weights: Words) -> Row {
        let weight = i32::from(weights.0[LANE as usize]);
        Row(from_fn(|i| {
            let product = i32::from(evidence.0[i] as i8) * 64 * weight;
            let sum = i64::from(sum.0[i]) + i64::from((product + (1 << 14)) >> 15);
            sum.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
        }))
    }

    /// Cumulative starts of the distribution that `scores` describe, in
    /// units of 1/512 bit.
    #[inline]
    pub fn distribution(scores: Row) -> Row {
        let best = scores.0.iter().fold(i16::MIN, |a, &b| a.max(b));
        let parts: [u32; 16] = from_fn(|i| {
            let behind = best.wrapping_sub(scores.0[i]) as u16;
            let mantissa = 0x7fff ^ (behind << 7) >> 2;
            u32::from(mantissa) >> (behind >> 9).min(31)
        });
        let sum: u32 = parts.iter().sum();
        let scale = (((1 << TOTAL_BITS) - 16) << 15) / sum.max(1);
        let mut start = 0;
        Row(parts.map(|part| {
            let this = start;
            start += 1 + ((part * scale) >> 15) as i16;
            this
        }))
    }

    /// The first symbol with the highest score.
    #[inline]
    pub fn leader(scores: Row) -> usize {
        let best = scores.0.iter().fold(i16::MIN, |a, &b| a.max(b));
        scores.0.iter().position(|&x| x == best).unwrap_or(0)
    }

    /// Fill in all starts but the last, which is always 2^15.
    #[inline]
    pub fn store(distribution: Row, starts: &mut [u16; 17]) {
        for (start, value) in starts.iter_mut().zip(distribution.0) {
            *start = value as u16;
        }
    }

    /// The symbol whose interval contains `value`.
    #[inline]
    pub fn symbol(distribution: Row, value: u16) -> usize {
        distribution.0[1..]
            .iter()
            .filter(|&&start| start as u16 <= value)
            .count()
    }

    /// Ideal minus actual width of every symbol.
    #[inline]
    pub fn gradient(distribution: Row, outcome: Row) -> Row {
        Row(from_fn(|i| {
            let end = distribution
                .0
                .get(i + 1)
                .map_or(1 << TOTAL_BITS, |&x| x as u16);
            let share = end.wrapping_sub(distribution.0[i] as u16);
            (outcome.0[i] as u16).wrapping_sub(share) as i16
        }))
    }

    /// The gradient in 1/2^7, after adding `dither` below 2^8.
    #[inline]
    pub fn coarse(gradient: Row, dither: i16) -> Row {
        Row(gradient.0.map(|x| x.saturating_add(dither) >> 8))
    }

    #[inline]
    pub fn narrow(row: Row) -> Bytes {
        Bytes(row.0.map(|x| x as u8))
    }

    /// Sum over the symbols of evidence times gradient, for eight inputs.
    #[inline]
    pub fn agreement(evidence: &[Bytes; 8], gradient: Bytes) -> Words {
        Words(from_fn(|input| {
            let mut sum = 0i16;
            for i in 0..16 {
                let product =
                    i16::from(evidence[input].0[i] as i8) * i16::from(gradient.0[i] as i8);
                sum = sum.wrapping_add(product);
            }
            sum
        }))
    }

    /// A 128th of the agreement, after adding `dither` below 2^7.
    #[inline]
    pub fn step(agreement: Words, dither: i16) -> Words {
        Words(agreement.0.map(|x| x.saturating_add(dither) >> 7))
    }
}

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
pub(super) mod neon {
    use super::{TAG_MASK, TOTAL_BITS};
    use std::arch::aarch64::*;

    pub type Bytes = uint8x16_t;
    pub type Words = int16x8_t;

    #[derive(Clone, Copy)]
    #[repr(C, align(32))]
    pub struct Row(int16x8_t, int16x8_t);

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn bytes(values: [u8; 16]) -> Bytes {
        let value = u128::from_le_bytes(values);
        vreinterpretq_u8_u64(vcombine_u64(
            vcreate_u64(value as u64),
            vcreate_u64((value >> 64) as u64),
        ))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn words(values: [i16; 8]) -> Words {
        let half = |values: &[i16]| {
            let value = values
                .iter()
                .rev()
                .fold(0, |value, &x| value << 16 | u64::from(x as u16));
            vcreate_s16(value)
        };
        vcombine_s16(half(&values[..4]), half(&values[4..]))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn row(values: [i16; 16]) -> Row {
        let half = |at: usize| words(std::array::from_fn(|i| values[at + i]));
        Row(half(0), half(8))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    fn to_array(values: uint16x8_t) -> [u16; 8] {
        let values = vreinterpretq_u64_u16(values);
        let (a, b) = (vgetq_lane_u64::<0>(values), vgetq_lane_u64::<1>(values));
        [
            a as u16,
            (a >> 16) as u16,
            (a >> 32) as u16,
            (a >> 48) as u16,
            b as u16,
            (b >> 16) as u16,
            (b >> 32) as u16,
            (b >> 48) as u16,
        ]
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn tag(value: u32) -> Bytes {
        vreinterpretq_u8_u32(vdupq_n_u32(value))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn states(slot: Bytes, tag: Bytes) -> Bytes {
        let difference = veorq_u8(slot, tag);
        let foreign = vtstq_u32(vreinterpretq_u32_u8(difference), vdupq_n_u32(TAG_MASK));
        vbicq_u8(difference, vreinterpretq_u8_u32(foreign))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn lookup(table: &[Bytes; 2], index: Bytes) -> Bytes {
        vqtbl2q_u8(uint8x16x2_t(table[0], table[1]), index)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn masked(mask: Bytes, value: i8) -> Bytes {
        vandq_u8(mask, vdupq_n_u8(value as u8))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn choose(mask: Bytes, a: Bytes, b: Bytes) -> Bytes {
        vbslq_u8(mask, a, b)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn or(a: Bytes, b: Bytes) -> Bytes {
        vorrq_u8(a, b)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn add(a: Words, b: Words) -> Words {
        vqaddq_s16(a, b)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn add_row(a: Row, b: Row) -> Row {
        Row(vqaddq_s16(a.0, b.0), vqaddq_s16(a.1, b.1))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn add_eighth(sum: Row, row: Row) -> Row {
        Row(
            vsraq_n_s16::<3>(sum.0, row.0),
            vsraq_n_s16::<3>(sum.1, row.1),
        )
    }

    #[inline]
    #[target_feature(enable = "neon,rdm")]
    pub fn add_product<const LANE: i32>(sum: Row, evidence: Bytes, weights: Words) -> Row {
        let evidence = vreinterpretq_s8_u8(evidence);
        let low = vshll_n_s8::<6>(vget_low_s8(evidence));
        let high = vshll_high_n_s8::<6>(evidence);
        Row(
            vqrdmlahq_laneq_s16::<LANE>(sum.0, low, weights),
            vqrdmlahq_laneq_s16::<LANE>(sum.1, high, weights),
        )
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn distribution(scores: Row) -> Row {
        let best = vdupq_n_s16(vmaxvq_s16(vmaxq_s16(scores.0, scores.1)));
        let part = |scores: int16x8_t| {
            let behind = vreinterpretq_u16_s16(vsubq_s16(best, scores));
            let fraction = vshrq_n_u16::<2>(vshlq_n_u16::<7>(behind));
            let mantissa = veorq_u16(vdupq_n_u16(0x7fff), fraction);
            let places = vnegq_s16(vreinterpretq_s16_u16(vshrq_n_u16::<9>(behind)));
            vreinterpretq_s16_u16(vshlq_u16(mantissa, places))
        };
        let (a, b) = (part(scores.0), part(scores.1));
        let sum = vaddlvq_u16(vreinterpretq_u16_s16(a)) + vaddlvq_u16(vreinterpretq_u16_s16(b));
        // The best symbol alone keeps the sum above zero.
        let scale = vdupq_n_s16(((((1 << TOTAL_BITS) - 16) << 15) / sum.max(1)) as i16);
        let (a, b) = (vqdmulhq_s16(a, scale), vqdmulhq_s16(b, scale));
        // Sums of all earlier symbols; each symbol then gets one more.
        let zero = vdupq_n_s16(0);
        let before = |x: int16x8_t| {
            let x = vaddq_s16(x, vextq_s16::<7>(zero, x));
            let x = vaddq_s16(x, vextq_s16::<6>(zero, x));
            vaddq_s16(x, vextq_s16::<4>(zero, x))
        };
        let one = vdupq_n_s16(1);
        let first = before(vextq_s16::<7>(zero, vaddq_s16(a, one)));
        let second = before(vextq_s16::<7>(vaddq_s16(a, one), vaddq_s16(b, one)));
        Row(first, vaddq_s16(second, vdupq_laneq_s16::<7>(first)))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn leader(scores: Row) -> usize {
        let best = vdupq_n_s16(vmaxvq_s16(vmaxq_s16(scores.0, scores.1)));
        let low = vceqq_s16(scores.0, best);
        let high = vceqq_s16(scores.1, best);
        let equal = vuzp1q_u8(vreinterpretq_u8_u16(low), vreinterpretq_u8_u16(high));
        // Four bits for every symbol.
        let equal = vreinterpret_u64_u8(vshrn_n_u16::<4>(vreinterpretq_u16_u8(equal)));
        vget_lane_u64::<0>(equal).trailing_zeros() as usize / 4
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn store(distribution: Row, starts: &mut [u16; 17]) {
        starts[..8].copy_from_slice(&to_array(vreinterpretq_u16_s16(distribution.0)));
        starts[8..16].copy_from_slice(&to_array(vreinterpretq_u16_s16(distribution.1)));
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn symbol(distribution: Row, value: u16) -> usize {
        let value = vdupq_n_u16(value);
        let low = vcgeq_u16(value, vreinterpretq_u16_s16(distribution.0));
        let high = vcgeq_u16(value, vreinterpretq_u16_s16(distribution.1));
        let reached = vuzp1q_u8(vreinterpretq_u8_u16(low), vreinterpretq_u8_u16(high));
        // Every reached start adds 255, and the first is always reached.
        (!vaddvq_u8(reached) & 15) as usize
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn gradient(distribution: Row, outcome: Row) -> Row {
        let end = vdupq_n_s16(i16::MIN);
        let first = vsubq_s16(
            vextq_s16::<1>(distribution.0, distribution.1),
            distribution.0,
        );
        let second = vsubq_s16(vextq_s16::<1>(distribution.1, end), distribution.1);
        Row(vsubq_s16(outcome.0, first), vsubq_s16(outcome.1, second))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn coarse(gradient: Row, dither: i16) -> Row {
        let dither = vdupq_n_s16(dither);
        Row(
            vshrq_n_s16::<8>(vqaddq_s16(gradient.0, dither)),
            vshrq_n_s16::<8>(vqaddq_s16(gradient.1, dither)),
        )
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn narrow(row: Row) -> Bytes {
        vuzp1q_u8(vreinterpretq_u8_s16(row.0), vreinterpretq_u8_s16(row.1))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn agreement(evidence: &[Bytes; 8], gradient: Bytes) -> Words {
        let gradient = vreinterpretq_s8_u8(gradient);
        let products = |evidence: Bytes| {
            let evidence = vreinterpretq_s8_u8(evidence);
            let low = vmull_s8(vget_low_s8(evidence), vget_low_s8(gradient));
            vmlal_high_s8(low, evidence, gradient)
        };
        let pair = |i: usize| vpaddq_s16(products(evidence[i]), products(evidence[i + 1]));
        vpaddq_s16(vpaddq_s16(pair(0), pair(2)), vpaddq_s16(pair(4), pair(6)))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn step(agreement: Words, dither: i16) -> Words {
        vshrq_n_s16::<7>(vqaddq_s16(agreement, vdupq_n_s16(dither)))
    }
}
