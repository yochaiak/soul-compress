//! Range asymmetric numeral systems with a 64-bit state and 32-bit words.
//!
//! The coder is a stack: the encoder works backwards through a chunk so that
//! the decoder can work forwards.

use super::vector::TOTAL_BITS;

/// The state never falls below this bound between two symbols.
const LOWEST: u64 = 1 << 31;

/// A symbol's share of a distribution.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Interval {
    pub start: u16,
    pub width: u16,
}

/// One direction of coding, seen from the model.
pub(super) trait Coder {
    const DECODES: bool;
    /// Decoding: the position that selects the next symbol.
    fn position(&self) -> u16;
    /// Encoding: the next symbol.
    fn symbol(&self) -> usize;
    /// Move past the symbol with this interval.
    fn advance(&mut self, symbol: Interval);
}

/// Append the coded form of `symbols`, whose last word is read first.
pub(super) fn encode(symbols: &[Interval], words: &mut Vec<u32>, output: &mut Vec<u8>) {
    words.clear();
    let mut state = LOWEST;
    for symbol in symbols.iter().rev() {
        let (start, width) = (u64::from(symbol.start), u64::from(symbol.width));
        if state >= width << (63 - TOTAL_BITS) {
            words.push(state as u32);
            state >>= 32;
        }
        state = (state / width) << TOTAL_BITS | (state % width + start);
    }
    output.extend(state.to_le_bytes());
    for word in words.iter().rev() {
        output.extend(word.to_le_bytes());
    }
}

/// Reads one chunk. Missing words read as zero and are reported at the end.
pub(super) struct Decoder<'a> {
    state: u64,
    words: &'a [[u8; 4]],
    next: usize,
}

impl<'a> Decoder<'a> {
    fn new(chunk: &'a [u8]) -> Option<Self> {
        let (state, words) = chunk.split_first_chunk()?;
        let (words, rest) = words.as_chunks();
        let state = u64::from_le_bytes(*state);
        (rest.is_empty() && state >= LOWEST).then_some(Decoder {
            state,
            words,
            next: 0,
        })
    }

    /// Split the first chunk off `input`, which begins with its length.
    pub(super) fn open(input: &mut &'a [u8]) -> Option<Self> {
        let (length, rest) = input.split_first_chunk()?;
        let length = u32::from_le_bytes(*length) as usize;
        let (chunk, rest) = rest.split_at_checked(length)?;
        *input = rest;
        Self::new(chunk)
    }

    /// Whether exactly the whole chunk has been used and it was the encoder's.
    pub(super) fn is_finished(&self) -> bool {
        self.state == LOWEST && self.next == self.words.len()
    }
}

impl Coder for Decoder<'_> {
    const DECODES: bool = true;

    #[inline(always)]
    fn position(&self) -> u16 {
        self.state as u16 & ((1 << TOTAL_BITS) - 1)
    }

    fn symbol(&self) -> usize {
        0
    }

    /// The interval contains the position.
    #[inline(always)]
    fn advance(&mut self, symbol: Interval) {
        let inside = u64::from(self.position().wrapping_sub(symbol.start));
        self.state = u64::from(symbol.width) * (self.state >> TOTAL_BITS) + inside;
        if self.state < LOWEST {
            let word = self
                .words
                .get(self.next)
                .map_or(0, |&x| u32::from_le_bytes(x));
            self.state = self.state << 32 | u64::from(word);
            self.next += 1;
        }
    }
}

/// Collects the intervals of a chunk, because it is coded backwards.
pub(super) struct Collector {
    /// The current byte, its upper half first.
    pub byte: usize,
    pub symbols: Vec<Interval>,
    pub next: usize,
}

impl Coder for Collector {
    const DECODES: bool = false;

    fn position(&self) -> u16 {
        0
    }

    #[inline(always)]
    fn symbol(&self) -> usize {
        self.byte >> 4 & 15
    }

    #[inline(always)]
    fn advance(&mut self, symbol: Interval) {
        if let Some(place) = self.symbols.get_mut(self.next) {
            *place = symbol;
        }
        self.next += 1;
        self.byte <<= 4;
    }
}
