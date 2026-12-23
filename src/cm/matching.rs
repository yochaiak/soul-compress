//! Prediction from the most recent occurrence of the current context.

use super::contexts::Trace;
use super::tables::{spread, Adaptive, Tables};

const VERIFIED_BYTES: u64 = 400;
const SHORTEST: usize = 4;
const LENGTH_LIMIT: usize = 65_535;

/// Follows one earlier position in the history and predicts the byte found there.
///
/// After a mismatch it keeps following the same position, with its recent
/// misses as part of the confidence context, until it finds another match or
/// misses eight times in a row.
pub(super) struct Match {
    index: Vec<u32>,
    minimum: u32,
    /// Position of the expected byte, or zero when nothing is followed.
    source: u64,
    length: usize,
    misses: u8,
    expected: u8,
    predicted: Option<bool>,
    context: usize,
    confidence: [Adaptive; 256],
}

impl Match {
    /// An index of contexts of `minimum` bytes with `1 << index_bits` entries.
    pub(super) fn new(index_bits: u8, minimum: u32) -> Self {
        Match {
            index: vec![0; 1 << index_bits],
            minimum,
            source: 0,
            length: 0,
            misses: 0,
            expected: 0,
            predicted: None,
            context: 0,
            confidence: [Adaptive::new(3 << 20, 3); 256],
        }
    }

    /// The expected byte, or zero without one, and the length of the match before it.
    pub(super) fn expected(&self) -> (u8, usize) {
        (self.expected, self.length)
    }

    /// Logit of the next bit, and a confidence level that is zero without a prediction.
    #[inline(always)]
    pub(super) fn predict(&mut self, partial: usize, bit: usize, tables: &Tables) -> (i32, usize) {
        self.predicted = None;
        let expected = usize::from(self.expected) | 256;
        if self.source == 0 || expected >> (8 - bit) != partial {
            return (0, 0);
        }
        let one = expected >> (7 - bit) & 1 == 1;
        self.predicted = Some(one);
        let length = self.length.min(63);
        let bucket = if length < 16 { length } else { 12 + length / 4 };
        self.context = bucket | usize::from(self.misses & 7) << 5;
        let logit = self.confidence[self.context].logit(tables);
        (if one { logit } else { -logit }, 1 + bucket / 6)
    }

    #[inline(always)]
    pub(super) fn update(&mut self, bit: bool, tables: &Tables) {
        if let Some(predicted) = self.predicted {
            self.confidence[self.context].update(predicted == bit, 1023, tables);
        }
    }

    /// Account for the byte just appended to the trace.
    pub(super) fn advance(&mut self, trace: &Trace, byte: u8) {
        let position = trace.position();
        if self.source > 0 {
            let hit = self.expected == byte;
            self.length = if hit && self.length > 0 {
                (self.length + 1).min(LENGTH_LIMIT)
            } else {
                0
            };
            self.misses = self.misses << 1 | u8::from(!hit);
            self.source += 1;
            if self.misses == u8::MAX {
                self.source = 0;
            }
        }

        let context = trace.recent() << (64 - 8 * self.minimum);
        let slot = spread(context, self.index.len().trailing_zeros());
        let candidate = std::mem::replace(&mut self.index[slot], position as u32);
        let distance = u64::from((position as u32).wrapping_sub(candidate));
        if self.length == 0 && candidate > 0 && (1..trace.window()).contains(&distance) {
            let source = position - distance;
            let length = (1..=VERIFIED_BYTES.min(source))
                .take_while(|&back| trace.at(source - back) == trace.at(position - back))
                .count();
            if length >= SHORTEST {
                self.length = length;
                self.source = source;
                self.misses = 0;
            }
        }
        self.expected = if self.source > 0 {
            trace.at(self.source)
        } else {
            0
        };
    }
}

#[cfg(test)]
mod tests {
    use super::Match;
    use crate::cm::contexts::Trace;
    use crate::cm::tables::TABLES;

    fn follow(text: &[u8], minimum: u32) -> Match {
        let mut trace = Trace::new(1 << 14);
        let mut matching = Match::new(10, minimum);
        for &byte in text {
            trace.append(byte);
            matching.advance(&trace, byte);
        }
        matching
    }

    #[test]
    fn repeats_are_followed_through_a_mismatch() {
        assert_eq!(follow(b"0123456789-----0123", 4).expected(), (b'4', 4));
        assert_eq!(follow(b"0123456789-----0123", 8).expected(), (0, 0));
        assert_eq!(follow(b"0123456789-----0123x", 4).expected(), (b'5', 0));
        assert_eq!(follow(b"0123456789-----0123x5", 4).expected(), (b'6', 0));
        assert_eq!(follow(b"no such context", 4).expected(), (0, 0));
    }

    #[test]
    fn only_bits_consistent_with_the_expected_byte_are_predicted() {
        let mut matching = follow(b"0123456789abcdef0123456789", 8);
        // The expected byte is 'a', 0b0110_0001.
        let (zero, level) = matching.predict(1, 0, &TABLES);
        assert!(zero < 0 && level > 0);
        let (one, _) = matching.predict(0b10, 1, &TABLES);
        assert!(one > 0);
        assert_eq!(matching.predict(0b11, 1, &TABLES), (0, 0));
    }
}
