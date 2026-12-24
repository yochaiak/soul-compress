//! Range asymmetric numeral systems with a 64-bit state and 32-bit words.
//!
//! The coder is a stack: the encoder works backwards through a chunk so that
//! the decoder can work forwards.

use super::vector::TOTAL_BITS;
use crate::invalid;
use std::io::{self, Read};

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
    /// Encoding: the current byte.
    fn byte(&self) -> u8;
    /// Encoding: its upper or lower half.
    fn symbol<const HALF: usize>(&self) -> usize;
    /// Move past the symbol with this interval.
    fn advance(&mut self, symbol: Interval);
}

/// Append `number` in groups of seven bits, the lowest first.
pub(super) fn write_varint(output: &mut Vec<u8>, mut number: usize) {
    while number > 127 {
        output.push(number as u8 | 128);
        number >>= 7;
    }
    output.push(number as u8);
}

/// Read a number below 2^28 in its shortest form.
pub(super) fn read_varint(input: &mut impl Read) -> io::Result<usize> {
    let mut number = 0;
    for shift in [0, 7, 14, 21] {
        let mut byte = [0];
        input.read_exact(&mut byte)?;
        number |= usize::from(byte[0] & 127) << shift;
        if byte[0] < 128 {
            // A zero in the last group would be a second spelling.
            if byte[0] == 0 && shift > 0 {
                break;
            }
            return Ok(number);
        }
    }
    Err(invalid("noncanonical integer"))
}

/// Append the coded form of `symbols`, whose last word is read first. It
/// begins with one more than the number of words.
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
    write_varint(output, words.len() + 1);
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
    /// Split the state and `words` words off `input`.
    pub(super) fn open(input: &mut &'a [u8], words: usize) -> Option<Self> {
        let (state, rest) = input.split_first_chunk()?;
        let (words, rest) = rest.split_at_checked(4 * words)?;
        *input = rest;
        let state = u64::from_le_bytes(*state);
        (state >= LOWEST).then_some(Decoder {
            state,
            words: words.as_chunks().0,
            next: 0,
        })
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

    fn byte(&self) -> u8 {
        0
    }

    fn symbol<const HALF: usize>(&self) -> usize {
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
    pub byte: u8,
    pub symbols: Vec<Interval>,
    pub next: usize,
}

impl Coder for Collector {
    const DECODES: bool = false;

    fn position(&self) -> u16 {
        0
    }

    #[inline(always)]
    fn byte(&self) -> u8 {
        self.byte
    }

    #[inline(always)]
    fn symbol<const HALF: usize>(&self) -> usize {
        let byte = usize::from(self.byte);
        if HALF == 0 {
            byte >> 4
        } else {
            byte & 15
        }
    }

    #[inline(always)]
    fn advance(&mut self, symbol: Interval) {
        if let Some(place) = self.symbols.get_mut(self.next) {
            *place = symbol;
        }
        self.next += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{encode, read_varint, write_varint, Coder, Decoder, Interval, TOTAL_BITS};

    #[test]
    fn coded_symbols_return_in_order() {
        let mut state = 1u32;
        let symbols: Vec<_> = (0..5000)
            .map(|_| {
                state = state.wrapping_mul(0x9e37_79b1).wrapping_add(12_345);
                let width = match state >> 30 {
                    0 => 1,
                    1 => (1 << TOTAL_BITS) - 15,
                    _ => 1 + (state >> 18 & 0x1fff),
                };
                let start = (state >> 3) % ((1 << TOTAL_BITS) - width + 1);
                Interval {
                    start: start as u16,
                    width: width as u16,
                }
            })
            .collect();
        for count in [0, 1, 2, 100, 5000] {
            let mut output = Vec::new();
            encode(&symbols[..count], &mut Vec::new(), &mut output);
            let mut input = &output[..];
            let words = read_varint(&mut input).unwrap() - 1;
            let mut decoder = Decoder::open(&mut input, words).unwrap();
            assert!(input.is_empty());
            for symbol in &symbols[..count] {
                let position = decoder.position();
                assert!(position.wrapping_sub(symbol.start) < symbol.width);
                decoder.advance(*symbol);
            }
            assert!(decoder.is_finished());
        }
    }

    #[test]
    fn numbers_have_one_spelling() {
        for number in [0, 1, 127, 128, 16_383, 16_384, (1 << 28) - 1] {
            let mut output = Vec::new();
            write_varint(&mut output, number);
            assert_eq!(read_varint(&mut &output[..]).unwrap(), number);
            assert!(read_varint(&mut &output[..output.len() - 1]).is_err());
        }
        for damaged in [&[128, 0][..], &[255, 128, 0], &[128, 128, 128, 128, 1]] {
            assert!(read_varint(&mut &damaged[..]).is_err());
        }
    }
}
