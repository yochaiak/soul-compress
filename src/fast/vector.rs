//! The arithmetic of the fast model on groups of sixteen symbols.
//!
//! Three implementations return identical results: plain integer code for every
//! platform, NEON for 64-bit ARM, and AVX2 for the 64-bit x86 processors that
//! have it. `docs/FORMAT.md` defines the operations.

/// Fraction bits of the cumulative starts: every distribution sums to 2^15.
pub(super) const TOTAL_BITS: u32 = 15;
/// Bits that identify a slot, three in each byte of a repeated 32-bit word.
pub(super) const TAG_MASK: u32 = 0xe0e0_e0e0;

#[cfg(any(test, not(all(target_arch = "aarch64", target_feature = "neon"))))]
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

    /// Nothing, because there is no portable hint for the cache.
    #[inline]
    pub fn prefetch<T>(_: &T) {}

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

    /// `sum` plus `row` divided by 2^`SHIFT`, rounded down.
    #[inline]
    pub fn add_part<const SHIFT: i32>(sum: Row, row: Row) -> Row {
        Row(from_fn(|i| sum.0[i].wrapping_add(row.0[i] >> SHIFT)))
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

    /// `row` times 2^`shift`, for small numbers.
    #[inline]
    pub fn scaled(row: Row, shift: i16) -> Row {
        Row(row.0.map(|x| x << shift))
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

    /// The agreement divided by 2^`shift`, after adding `dither` below that.
    #[inline]
    pub fn step(agreement: Words, dither: i16, shift: i16) -> Words {
        Words(agreement.0.map(|x| x.saturating_add(dither) >> shift))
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

    /// Tell the cache that `place` will be used soon.
    #[inline]
    #[allow(unsafe_code)]
    pub fn prefetch<T>(place: &T) {
        // SAFETY: the instruction is a hint without any effect on the program.
        unsafe {
            std::arch::asm!(
                "prfm pldl1keep, [{}]",
                in(reg) place,
                options(readonly, nostack, preserves_flags)
            );
        }
    }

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
    pub fn add_part<const SHIFT: i32>(sum: Row, row: Row) -> Row {
        Row(
            vsraq_n_s16::<SHIFT>(sum.0, row.0),
            vsraq_n_s16::<SHIFT>(sum.1, row.1),
        )
    }

    #[inline]
    #[cfg_attr(target_feature = "rdm", target_feature(enable = "neon,rdm"))]
    #[cfg_attr(not(target_feature = "rdm"), target_feature(enable = "neon"))]
    pub fn add_product<const LANE: i32>(sum: Row, evidence: Bytes, weights: Words) -> Row {
        let evidence = vreinterpretq_s8_u8(evidence);
        let low = vshll_n_s8::<6>(vget_low_s8(evidence));
        let high = vshll_high_n_s8::<6>(evidence);
        // One instruction where the target has it, and else two that agree.
        #[cfg(target_feature = "rdm")]
        return Row(
            vqrdmlahq_laneq_s16::<LANE>(sum.0, low, weights),
            vqrdmlahq_laneq_s16::<LANE>(sum.1, high, weights),
        );
        #[cfg(not(target_feature = "rdm"))]
        Row(
            vqaddq_s16(sum.0, vqrdmulhq_laneq_s16::<LANE>(low, weights)),
            vqaddq_s16(sum.1, vqrdmulhq_laneq_s16::<LANE>(high, weights)),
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
    pub fn scaled(row: Row, shift: i16) -> Row {
        let shift = vdupq_n_s16(shift);
        Row(vshlq_s16(row.0, shift), vshlq_s16(row.1, shift))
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
    pub fn step(agreement: Words, dither: i16, shift: i16) -> Words {
        vshlq_s16(
            vqaddq_s16(agreement, vdupq_n_s16(dither)),
            vdupq_n_s16(-shift),
        )
    }
}

#[cfg(target_arch = "x86_64")]
pub(super) mod avx2 {
    use super::{TAG_MASK, TOTAL_BITS};
    use std::arch::x86_64::*;

    pub type Bytes = __m128i;
    pub type Words = __m128i;

    #[derive(Clone, Copy)]
    #[repr(transparent)]
    pub struct Row(__m256i);

    /// Tell the cache that `place` will be used soon.
    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn prefetch<T>(place: &T) {
        _mm_prefetch::<_MM_HINT_T0>(std::ptr::from_ref(place).cast());
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn bytes(values: [u8; 16]) -> Bytes {
        let value = u128::from_le_bytes(values);
        _mm_set_epi64x((value >> 64) as i64, value as i64)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn words(values: [i16; 8]) -> Words {
        let half = |values: &[i16]| {
            let numbers = values.iter().rev();
            numbers.fold(0, |value, &x| value << 16 | i64::from(x as u16))
        };
        _mm_set_epi64x(half(&values[4..]), half(&values[..4]))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn row(values: [i16; 16]) -> Row {
        let half = |at: usize| words(std::array::from_fn(|i| values[at + i]));
        Row(_mm256_set_m128i(half(8), half(0)))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn tag(value: u32) -> Bytes {
        _mm_set1_epi32(value as i32)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn states(slot: Bytes, tag: Bytes) -> Bytes {
        let difference = _mm_xor_si128(slot, tag);
        let foreign = _mm_and_si128(difference, _mm_set1_epi32(TAG_MASK as i32));
        _mm_and_si128(difference, _mm_cmpeq_epi32(foreign, _mm_setzero_si128()))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn lookup(table: &[Bytes; 2], index: Bytes) -> Bytes {
        // A set high bit selects zero, so each half ignores the other's indices.
        let low = _mm_shuffle_epi8(table[0], _mm_add_epi8(index, _mm_set1_epi8(0x70)));
        let high = _mm_shuffle_epi8(table[1], _mm_sub_epi8(index, _mm_set1_epi8(16)));
        _mm_or_si128(low, high)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn masked(mask: Bytes, value: i8) -> Bytes {
        _mm_and_si128(mask, _mm_set1_epi8(value))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn choose(mask: Bytes, a: Bytes, b: Bytes) -> Bytes {
        _mm_blendv_epi8(b, a, mask)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn or(a: Bytes, b: Bytes) -> Bytes {
        _mm_or_si128(a, b)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn add(a: Words, b: Words) -> Words {
        _mm_adds_epi16(a, b)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn add_row(a: Row, b: Row) -> Row {
        Row(_mm256_adds_epi16(a.0, b.0))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn add_part<const SHIFT: i32>(sum: Row, row: Row) -> Row {
        Row(_mm256_add_epi16(sum.0, _mm256_srai_epi16::<SHIFT>(row.0)))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn add_product<const LANE: i32>(sum: Row, evidence: Bytes, weights: Words) -> Row {
        let evidence = _mm256_slli_epi16::<6>(_mm256_cvtepi8_epi16(evidence));
        let lane = _mm256_set1_epi16(0x0100 + 0x0202 * LANE as i16);
        let weight = _mm256_shuffle_epi8(_mm256_broadcastsi128_si256(weights), lane);
        Row(_mm256_adds_epi16(
            sum.0,
            _mm256_mulhrs_epi16(evidence, weight),
        ))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn highest(scores: Row) -> __m256i {
        let half = _mm_max_epi16(
            _mm256_castsi256_si128(scores.0),
            _mm256_extracti128_si256::<1>(scores.0),
        );
        // The complement turns the highest number into the lowest unsigned one.
        let complement = _mm_xor_si128(half, _mm_set1_epi16(0x7fff));
        let best = _mm_cvtsi128_si32(_mm_minpos_epu16(complement)) as i16 ^ 0x7fff;
        _mm256_set1_epi16(best)
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn distribution(scores: Row) -> Row {
        let behind = _mm256_sub_epi16(highest(scores), scores.0);
        let fraction = _mm256_srli_epi16::<2>(_mm256_slli_epi16::<7>(behind));
        let mantissa = _mm256_xor_si256(_mm256_set1_epi16(0x7fff), fraction);
        // Shift right by `places` with a product: half of the power of two is
        // in the table, and 15 places are as good as more.
        let places = _mm256_min_epu16(_mm256_srli_epi16::<9>(behind), _mm256_set1_epi16(15));
        let powers = _mm256_broadcastsi128_si256(_mm_set1_epi64x(0x0102_0408_1020_4080));
        let low = _mm256_cmpgt_epi16(places, _mm256_set1_epi16(7));
        let index = _mm256_or_si256(places, _mm256_slli_epi16::<8>(places));
        let empty = _mm256_blendv_epi8(
            _mm256_set1_epi16(0x0080),
            _mm256_set1_epi16(0x8000u16 as i16),
            low,
        );
        let power = _mm256_shuffle_epi8(powers, _mm256_or_si256(index, empty));
        let twice = _mm256_add_epi16(mantissa, mantissa);
        let parts = _mm256_mulhi_epu16(twice, power);

        let sums = _mm256_madd_epi16(parts, _mm256_set1_epi16(1));
        let sums = _mm_add_epi32(
            _mm256_castsi256_si128(sums),
            _mm256_extracti128_si256::<1>(sums),
        );
        let sums = _mm_add_epi32(sums, _mm_unpackhi_epi64(sums, sums));
        let sum = _mm_cvtsi128_si32(sums) + _mm_extract_epi32::<1>(sums);
        // The best symbol alone keeps the sum above zero.
        let scale = (((1 << TOTAL_BITS) - 16) << 15) / (sum as u32).max(1);
        let twice = _mm256_add_epi16(parts, parts);
        let widths = _mm256_mulhi_epu16(twice, _mm256_set1_epi16(scale as i16));
        let widths = _mm256_add_epi16(widths, _mm256_set1_epi16(1));

        // Sums of all earlier symbols, first within each half.
        let before = _mm256_permute2x128_si256::<0x08>(widths, widths);
        let x = _mm256_alignr_epi8::<14>(widths, before);
        let x = _mm256_add_epi16(x, _mm256_slli_si256::<2>(x));
        let x = _mm256_add_epi16(x, _mm256_slli_si256::<4>(x));
        let x = _mm256_add_epi16(x, _mm256_slli_si256::<8>(x));
        let first = _mm256_permute2x128_si256::<0x08>(x, x);
        let last = _mm256_shuffle_epi8(first, _mm256_set1_epi16(0x0f0e));
        Row(_mm256_add_epi16(x, last))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn leader(scores: Row) -> usize {
        let equal = _mm256_cmpeq_epi16(scores.0, highest(scores));
        _mm256_movemask_epi8(equal).trailing_zeros() as usize / 2
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn store(distribution: Row, starts: &mut [u16; 17]) {
        let parts = [
            _mm256_extract_epi64::<0>(distribution.0),
            _mm256_extract_epi64::<1>(distribution.0),
            _mm256_extract_epi64::<2>(distribution.0),
            _mm256_extract_epi64::<3>(distribution.0),
        ];
        for (four, part) in starts.chunks_exact_mut(4).zip(parts) {
            four[0] = part as u16;
            four[1] = (part >> 16) as u16;
            four[2] = (part >> 32) as u16;
            four[3] = (part >> 48) as u16;
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn symbol(distribution: Row, value: u16) -> usize {
        let later = _mm256_cmpgt_epi16(distribution.0, _mm256_set1_epi16(value as i16));
        // The first start is always reached.
        (_mm256_movemask_epi8(later).trailing_zeros() / 2 - 1) as usize
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn gradient(distribution: Row, outcome: Row) -> Row {
        let end = _mm256_set1_epi16(i16::MIN);
        let next = _mm256_permute2x128_si256::<0x21>(distribution.0, end);
        let ends = _mm256_alignr_epi8::<2>(next, distribution.0);
        let shares = _mm256_sub_epi16(ends, distribution.0);
        Row(_mm256_sub_epi16(outcome.0, shares))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn coarse(gradient: Row, dither: i16) -> Row {
        let sum = _mm256_adds_epi16(gradient.0, _mm256_set1_epi16(dither));
        Row(_mm256_srai_epi16::<8>(sum))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn scaled(row: Row, shift: i16) -> Row {
        Row(_mm256_sll_epi16(row.0, _mm_cvtsi32_si128(shift.into())))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn narrow(row: Row) -> Bytes {
        _mm_packs_epi16(
            _mm256_castsi256_si128(row.0),
            _mm256_extracti128_si256::<1>(row.0),
        )
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn agreement(evidence: &[Bytes; 8], gradient: Bytes) -> Words {
        let gradient = _mm256_cvtepi8_epi16(gradient);
        let products = |i: usize| _mm256_madd_epi16(_mm256_cvtepi8_epi16(evidence[i]), gradient);
        let four = |i: usize| {
            let sums = _mm256_hadd_epi32(
                _mm256_hadd_epi32(products(i), products(i + 1)),
                _mm256_hadd_epi32(products(i + 2), products(i + 3)),
            );
            _mm_add_epi32(
                _mm256_castsi256_si128(sums),
                _mm256_extracti128_si256::<1>(sums),
            )
        };
        _mm_packs_epi32(four(0), four(4))
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn step(agreement: Words, dither: i16, shift: i16) -> Words {
        let sum = _mm_adds_epi16(agreement, _mm_set1_epi16(dither));
        _mm_sra_epi16(sum, _mm_cvtsi32_si128(shift.into()))
    }
}

#[cfg(all(test, any(target_arch = "aarch64", target_arch = "x86_64")))]
mod tests {
    /// A small deterministic generator whose numbers are often extreme.
    struct Noise(u32);

    impl Noise {
        fn number(&mut self) -> i16 {
            self.0 = self.0.wrapping_mul(0x915f_77f5).wrapping_add(0x3c6e_f35f);
            let value = (self.0 >> 12) as i16;
            match self.0 >> 28 {
                0 => i16::MAX,
                1 => i16::MIN,
                2..=6 => value >> 7,
                _ => value,
            }
        }

        fn below(&mut self, end: i16) -> i16 {
            self.number().rem_euclid(end)
        }

        fn numbers<const N: usize>(&mut self) -> [i16; N] {
            std::array::from_fn(|_| self.number())
        }
    }

    /// The bytes of a group of numbers.
    #[allow(unsafe_code)]
    fn raw<T: Copy>(group: T) -> Vec<u8> {
        let begin = std::ptr::from_ref(&group).cast();
        // SAFETY: every group consists of integers without padding.
        unsafe { std::slice::from_raw_parts(begin, size_of::<T>()).to_vec() }
    }

    /// Results of all operations of one implementation for numbers within the
    /// limits that the model keeps.
    macro_rules! results {
        ($implementation:ident, $seed:expr) => {{
            use super::$implementation as v;
            let mut noise = Noise($seed);
            let mut results = Vec::new();
            macro_rules! keep {
                ($value:expr) => {{
                    let value = $value;
                    results.push((stringify!($value), raw(value)));
                    value
                }};
            }
            let mut bytes = |end: i16| v::bytes(std::array::from_fn(|_| noise.below(end) as u8));
            let tables = [bytes(256), bytes(256)];
            let (index, slot, other) = (bytes(32), bytes(256), bytes(256));
            let mask = v::bytes(std::array::from_fn(|i| if i == 3 { 255 } else { 0 }));
            let tag = v::tag(u32::from(noise.number() as u16) << 5 & super::TAG_MASK);
            keep!(v::states(slot, tag));
            keep!(v::states(v::or(index, tag), tag));
            keep!(v::lookup(&tables, index));
            keep!(v::masked(mask, noise.number() as i8));
            keep!(v::choose(mask, slot, other));

            let weights = v::words(noise.numbers());
            keep!(v::add(weights, v::words(noise.numbers())));
            let evidence: [v::Bytes; 8] = std::array::from_fn(|_| {
                v::bytes(std::array::from_fn(|_| (noise.below(225) - 112) as u8))
            });
            let mut scores = v::row(noise.numbers());
            keep!(v::add_part::<2>(scores, v::row(noise.numbers())));
            keep!(v::add_part::<3>(scores, v::row(noise.numbers())));
            keep!(v::add_product::<0>(scores, evidence[0], weights));
            keep!(v::add_product::<3>(scores, evidence[3], weights));
            keep!(v::add_product::<4>(scores, evidence[4], weights));
            keep!(v::add_product::<7>(scores, evidence[7], weights));
            if $seed % 2 == 0 {
                scores = v::row(std::array::from_fn(|_| noise.below(3000)));
            }
            scores = keep!(v::add_row(scores, v::row(noise.numbers())));
            keep!(v::leader(scores));
            let distribution = keep!(v::distribution(scores));
            let mut starts = [0; 17];
            v::store(distribution, &mut starts);
            keep!(starts);
            for start in starts {
                keep!(v::symbol(distribution, start & 0x7fff));
                keep!(v::symbol(distribution, start.saturating_sub(1)));
            }
            let symbol = noise.below(16) as usize;
            let certain = ((1 << super::TOTAL_BITS) - 15) as u16 as i16;
            let outcome = std::array::from_fn(|i| if i == symbol { certain } else { 1 });
            let gradient = keep!(v::gradient(distribution, v::row(outcome)));
            let coarse = keep!(v::coarse(gradient, noise.below(256)));
            keep!(v::scaled(coarse, noise.below(3)));
            let agreement = keep!(v::agreement(&evidence, keep!(v::narrow(coarse))));
            let shift = 5 + noise.below(3);
            keep!(v::step(agreement, noise.below(1 << shift), shift));
            results
        }};
    }

    #[test]
    #[allow(unsafe_code, unused_unsafe)]
    fn every_implementation_calculates_alike() {
        #[cfg(target_arch = "x86_64")]
        if !is_x86_feature_detected!("avx2") {
            return;
        }
        for seed in 0..20_000 {
            let expected = results!(portable, seed);
            // SAFETY: the instructions were found above or belong to the target.
            #[cfg(target_arch = "x86_64")]
            let results = unsafe { results!(avx2, seed) };
            #[cfg(target_arch = "aarch64")]
            let results = unsafe { results!(neon, seed) };
            assert_eq!(results, expected, "seed {seed}");
        }
    }
}
