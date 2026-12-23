//! Fixed tables and adaptive probabilities shared by the model's components.
//!
//! Everything here is derived with integer arithmetic, so every platform
//! computes the same values.

use std::sync::LazyLock;

/// Largest magnitude in the logistic domain, in units of 1/256 nat.
pub(super) const LOGIT_LIMIT: i32 = 2815;

/// Bit-history bounds: the larger count allowed for each smaller count.
const HISTORY_CAPS: [usize; 6] = [24, 24, 14, 10, 6, 5];

pub(super) struct Tables {
    /// Probability of a one in 1/65536 for each logit, offset by the limit.
    squash: [u16; 2 * LOGIT_LIMIT as usize + 1],
    /// Logit of each probability in 1/4096.
    stretch: [i16; 4096],
    /// Successor of each bit-history state after a zero and after a one.
    pub(super) next: [[u8; 2]; 256],
    /// All ones for states that have seen only one bit value, else zero.
    pub(super) one_sided: [i32; 256],
    /// Initial adaptive probability for each bit-history state.
    pub(super) prior: [Adaptive; 256],
    /// Learning rate of an adaptive probability by its visit count, in 1/65536.
    rate: [u32; 1024],
}

pub(super) static TABLES: LazyLock<Tables> = LazyLock::new(Tables::build);

/// A probability of a one: 22 bits of value above 10 bits of visit count.
#[derive(Clone, Copy)]
pub(super) struct Adaptive(u32);

impl Adaptive {
    pub(super) const EVEN: Adaptive = Adaptive::new(1 << 21, 3);

    pub(super) const fn new(probability: u32, count: u32) -> Self {
        Adaptive(probability << 10 | count)
    }

    #[inline(always)]
    pub(super) fn probability(self) -> i32 {
        (self.0 >> 10) as i32
    }

    #[inline(always)]
    pub(super) fn logit(self, tables: &Tables) -> i32 {
        i32::from(tables.stretch[(self.0 >> 20) as usize])
    }

    /// Distance from one half on a linear scale, between -512 and 511.
    #[inline(always)]
    pub(super) fn lean(self) -> i32 {
        ((self.0 >> 16) as i32 - 32_768) >> 6
    }

    /// Move toward the coded bit by about 1 / (count + 1.5).
    #[inline(always)]
    pub(super) fn update(&mut self, bit: bool, limit: u32, tables: &Tables) {
        let count = self.0 & 1023;
        let probability = i64::from(self.0 >> 10);
        let target = if bit { (1 << 22) - 1 } else { 0 };
        let step = ((target - probability) * i64::from(tables.rate[count as usize])) >> 16;
        self.0 = ((probability + step) as u32) << 10 | (count + u32::from(count < limit));
    }
}

impl Tables {
    fn build() -> Self {
        // exponential[k] is 2^32 exp(-k / 256), rounded down at every step.
        let mut exponential = [1u64 << 32; LOGIT_LIMIT as usize + 1];
        for k in 1..exponential.len() {
            exponential[k] = (exponential[k - 1] * 4_278_222_805) >> 32;
        }
        let mut squash = [0; 2 * LOGIT_LIMIT as usize + 1];
        for x in 0..=LOGIT_LIMIT as usize {
            let probability = (1u64 << 48) / ((1 << 32) + exponential[x]);
            squash[LOGIT_LIMIT as usize + x] = probability.min(65_535) as u16;
            squash[LOGIT_LIMIT as usize - x] = (65_536 - probability).max(1) as u16;
        }

        let mut stretch = [0; 4096];
        let mut index = 0;
        for (probability, logit) in stretch.iter_mut().enumerate() {
            while index + 1 < squash.len() && usize::from(squash[index + 1]) <= probability * 16 + 8
            {
                index += 1;
            }
            *logit = (index as i32 - LOGIT_LIMIT) as i16;
        }

        let states = histories();
        let mut next = [[0; 2]; 256];
        let mut one_sided = [0; 256];
        let mut prior = [Adaptive::EVEN; 256];
        for (index, &(zeros, ones, _)) in states.iter().enumerate() {
            next[index] = [
                successor(&states, zeros, ones, 0),
                successor(&states, zeros, ones, 1),
            ];
            one_sided[index] = if zeros == 0 || ones == 0 { -1 } else { 0 };
            let share = ((ones as u64 * 100 + 40) << 22) / ((zeros + ones) as u64 * 100 + 80);
            prior[index] = Adaptive::new(share as u32, 3);
        }

        let mut rate = [0; 1024];
        for (count, rate) in rate.iter_mut().enumerate() {
            *rate = 131_072 / (2 * count as u32 + 3);
        }
        Tables {
            squash,
            stretch,
            next,
            one_sided,
            prior,
            rate,
        }
    }

    #[inline(always)]
    pub(super) fn squash(&self, logit: i32) -> i32 {
        i32::from(self.squash[(logit.clamp(-LOGIT_LIMIT, LOGIT_LIMIT) + LOGIT_LIMIT) as usize])
    }
}

/// Every representable (zeros, ones, last bit) history in order of total count.
fn histories() -> Vec<(usize, usize, usize)> {
    let mut states = Vec::new();
    for total in 0..=2 * HISTORY_CAPS[0] {
        for zeros in 0..=total {
            let ones = total - zeros;
            if !representable(zeros, ones) {
                continue;
            }
            if zeros == 0 || ones == 0 {
                states.push((zeros, ones, usize::from(ones > 0)));
            } else {
                states.push((zeros, ones, 0));
                states.push((zeros, ones, 1));
            }
        }
    }
    states
}

fn representable(zeros: usize, ones: usize) -> bool {
    HISTORY_CAPS
        .get(zeros.min(ones))
        .is_some_and(|&cap| zeros.max(ones) <= cap)
}

fn successor(states: &[(usize, usize, usize)], zeros: usize, ones: usize, bit: usize) -> u8 {
    let (mut same, mut other) = if bit == 1 {
        (ones, zeros)
    } else {
        (zeros, ones)
    };
    same += 1;
    if other > 1 {
        // Contradicted evidence is mostly forgotten.
        other = 1 + (other - 1).div_ceil(4);
    }
    while !representable(same, other) {
        if same >= other {
            same -= 1;
        } else {
            other -= 1;
        }
    }
    let (zeros, ones) = if bit == 1 {
        (other, same)
    } else {
        (same, other)
    };
    let last = if zeros == 0 || ones == 0 {
        usize::from(ones > 0)
    } else {
        bit
    };
    states
        .iter()
        .position(|&state| state == (zeros, ones, last))
        .expect("successor is representable") as u8
}

/// A final correction of the mixed logit, interpolated over 23 knots per context.
pub(super) struct Refinement {
    knots: Vec<[Adaptive; Refinement::KNOTS]>,
    nearest: (usize, usize),
}

impl Refinement {
    const KNOTS: usize = 23;
    const LIMIT: u32 = 127;

    pub(super) fn new(contexts: usize, tables: &Tables) -> Self {
        let mut identity = [Adaptive::EVEN; Refinement::KNOTS];
        for (index, knot) in identity.iter_mut().enumerate() {
            let probability = tables.squash(index as i32 * 256 - 2816);
            *knot = Adaptive::new((probability as u32) << 6, 6);
        }
        Refinement {
            knots: vec![identity; contexts],
            nearest: (0, 0),
        }
    }

    #[inline(always)]
    pub(super) fn refine(&mut self, logit: i32, context: usize) -> i32 {
        let position = (logit + 2816) as usize;
        let (index, weight) = (position >> 8, (position & 255) as i32);
        let row = &self.knots[context];
        self.nearest = (context, index + (weight as usize >> 7));
        (row[index].probability() * (256 - weight) + row[index + 1].probability() * weight) >> 14
    }

    #[inline(always)]
    pub(super) fn update(&mut self, bit: bool, tables: &Tables) {
        let (context, index) = self.nearest;
        self.knots[context][index].update(bit, Refinement::LIMIT, tables);
    }
}

/// Four times the base-two logarithm of a positive integer, linear between powers of two.
#[inline(always)]
pub(super) fn quarter_log(value: u64) -> i32 {
    let value = value.max(1);
    let exponent = value.ilog2();
    (4 * exponent + ((value << 2 >> exponent) & 3) as u32) as i32
}

const MULTIPLIER: u64 = 0x9e37_79b9_7f4a_7c15;
const FINALIZER: u64 = 0xd6e8_feb8_6659_fd93;

/// Thirty-two well-mixed bits of a context value and the number of its context.
#[inline(always)]
pub(super) fn hash(value: u64, salt: u64) -> u32 {
    let h = (value ^ salt.wrapping_mul(FINALIZER)).wrapping_mul(MULTIPLIER);
    ((h ^ h >> 32).wrapping_mul(FINALIZER) >> 32) as u32
}

/// The upper bits of a multiplicative hash.
#[inline(always)]
pub(super) fn spread(value: u64, bits: u32) -> usize {
    (value.wrapping_mul(MULTIPLIER) >> (64 - bits)) as usize
}

#[cfg(test)]
mod tests {
    use super::{histories, quarter_log, Adaptive, LOGIT_LIMIT, TABLES};

    #[test]
    fn logistic_tables_are_monotone_inverses() {
        let mut previous = 0;
        for logit in -LOGIT_LIMIT..=LOGIT_LIMIT {
            let probability = TABLES.squash(logit);
            assert!((1..=65_535).contains(&probability) && probability >= previous);
            assert_eq!(probability + TABLES.squash(-logit), 65_536);
            previous = probability;
        }
        assert_eq!(TABLES.squash(0), 32_768);
        assert_eq!(TABLES.squash(i32::MAX), TABLES.squash(LOGIT_LIMIT));
        for probability in 1..4096 {
            let logit = i32::from(TABLES.stretch[probability]);
            assert!(TABLES.squash(logit) <= probability as i32 * 16 + 8);
            assert!(TABLES.squash(logit + 1) > probability as i32 * 16 + 8);
        }
    }

    #[test]
    fn bit_histories_fit_in_a_byte_and_keep_one_sided_runs() {
        let states = histories();
        assert_eq!(states.len(), 235);
        let mut state = 0usize;
        for count in 1..60 {
            state = usize::from(TABLES.next[state][1]);
            assert_eq!(states[state], (0, count.min(24), 1));
            assert_eq!(TABLES.one_sided[state], -1);
        }
        state = usize::from(TABLES.next[state][0]);
        assert_eq!(states[state], (1, 7, 0));
        assert_eq!(TABLES.one_sided[state], 0);
    }

    #[test]
    fn adaptive_probabilities_approach_certainty_without_wrapping() {
        for bit in [false, true] {
            let mut value = Adaptive::EVEN;
            for _ in 0..100_000 {
                value.update(bit, 1023, &TABLES);
            }
            let distance = if bit {
                (1 << 22) - 1 - value.probability()
            } else {
                value.probability()
            };
            assert!((0..2048).contains(&distance), "{distance}");
        }
    }

    #[test]
    fn quarter_log_matches_powers_and_midpoints() {
        assert_eq!(quarter_log(0), 0);
        assert_eq!(quarter_log(1), 0);
        assert_eq!(quarter_log(2), 4);
        assert_eq!(quarter_log(3), 6);
        assert_eq!(quarter_log(5), 9);
        assert_eq!(quarter_log(1 << 40), 160);
    }
}
