//! Binary arithmetic coding with a 64-bit interval and 16-bit probabilities.
//!
//! A probability is the chance of a one bit in units of 1/65536 and always lies
//! in 1..=65535, so both parts of every split are nonempty.

#[derive(Clone, Copy)]
struct Interval {
    low: u64,
    high: u64,
}

impl Interval {
    const FULL: Interval = Interval {
        low: 0,
        high: u64::MAX,
    };

    /// The last value that stands for a one bit.
    #[inline(always)]
    fn split(self, probability: u32) -> u64 {
        let range = self.high - self.low;
        let p = u64::from(probability);
        self.low + (range >> 16) * p + (((range & 0xffff) * p) >> 16)
    }

    #[inline(always)]
    fn narrow(&mut self, bit: bool, split: u64) {
        if bit {
            self.high = split;
        } else {
            self.low = split + 1;
        }
    }

    /// Shift out the leading byte once both ends agree on it.
    #[inline(always)]
    fn settle(&mut self) -> Option<u8> {
        if (self.low ^ self.high) >> 56 != 0 {
            return None;
        }
        let byte = (self.high >> 56) as u8;
        self.low <<= 8;
        self.high = self.high << 8 | 0xff;
        Some(byte)
    }

    /// The fewest leading bytes that, followed by zeros, stay inside the interval.
    fn tail(self) -> ([u8; 8], usize) {
        if self.low == 0 {
            return ([0; 8], 0);
        }
        for len in 1..8 {
            let value = self.high & !(u64::MAX >> (8 * len));
            if value >= self.low {
                return (value.to_be_bytes(), len);
            }
        }
        (self.high.to_be_bytes(), 8)
    }
}

pub(super) struct Encoder<'a> {
    interval: Interval,
    output: &'a mut Vec<u8>,
}

impl<'a> Encoder<'a> {
    pub(super) fn new(output: &'a mut Vec<u8>) -> Self {
        Encoder {
            interval: Interval::FULL,
            output,
        }
    }

    #[inline(always)]
    pub(super) fn encode(&mut self, bit: bool, probability: u32) {
        let split = self.interval.split(probability);
        self.interval.narrow(bit, split);
        while let Some(byte) = self.interval.settle() {
            self.output.push(byte);
        }
    }

    pub(super) fn written(&self) -> usize {
        self.output.len()
    }

    pub(super) fn finish(self) {
        let (tail, len) = self.interval.tail();
        self.output.extend_from_slice(&tail[..len]);
    }
}

pub(super) struct Decoder<'a> {
    interval: Interval,
    value: u64,
    input: &'a [u8],
    taken: usize,
}

impl<'a> Decoder<'a> {
    pub(super) fn new(input: &'a [u8]) -> Self {
        let mut decoder = Decoder {
            interval: Interval::FULL,
            value: 0,
            input,
            taken: 0,
        };
        for _ in 0..8 {
            decoder.shift();
        }
        decoder
    }

    /// Bytes beyond the payload read as zero.
    #[inline(always)]
    fn shift(&mut self) {
        let byte = self.input.get(self.taken).copied().unwrap_or(0);
        self.value = self.value << 8 | u64::from(byte);
        self.taken += 1;
    }

    #[inline(always)]
    pub(super) fn decode(&mut self, probability: u32) -> bool {
        let split = self.interval.split(probability);
        let bit = self.value <= split;
        self.interval.narrow(bit, split);
        while self.interval.settle().is_some() {
            self.shift();
        }
        bit
    }

    /// Whether the payload is exactly the one the encoder writes for the decoded bits.
    pub(super) fn is_canonical(&self) -> bool {
        let settled = self.taken - 8;
        let (tail, len) = self.interval.tail();
        self.input.get(settled..) == Some(&tail[..len])
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Encoder};

    fn sequence(len: usize) -> Vec<(bool, u32)> {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        (0..len)
            .map(|index| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let probability = match index % 5 {
                    0 => 1,
                    1 => 65_535,
                    2 => 32_768,
                    _ => (state >> 48) as u32 % 65_535 + 1,
                };
                (state as u32 & 0xffff < probability, probability)
            })
            .collect()
    }

    #[test]
    fn every_length_round_trips_and_only_its_own_payload_is_canonical() {
        for len in (0..200).chain([20_000]) {
            let bits = sequence(len);
            let mut payload = Vec::new();
            let mut encoder = Encoder::new(&mut payload);
            for &(bit, probability) in &bits {
                encoder.encode(bit, probability);
            }
            encoder.finish();

            let mut decoder = Decoder::new(&payload);
            for &(bit, probability) in &bits {
                assert_eq!(decoder.decode(probability), bit, "length {len}");
            }
            assert!(decoder.is_canonical(), "length {len}");

            payload.push(0);
            let mut padded = Decoder::new(&payload);
            for &(bit, probability) in &bits {
                assert_eq!(padded.decode(probability), bit, "length {len}");
            }
            assert!(!padded.is_canonical(), "padded length {len}");
        }
    }

    #[test]
    fn improbable_bits_and_empty_payloads_stay_decodable() {
        let mut payload = Vec::new();
        let mut encoder = Encoder::new(&mut payload);
        for _ in 0..5_000 {
            encoder.encode(false, 65_535);
            encoder.encode(true, 1);
        }
        encoder.finish();
        assert_eq!(payload.len(), 20_000);
        let mut decoder = Decoder::new(&payload);
        for _ in 0..5_000 {
            assert!(!decoder.decode(65_535));
            assert!(decoder.decode(1));
        }
        assert!(decoder.is_canonical());

        assert!(Decoder::new(&[]).is_canonical());
        assert!(!Decoder::new(&[0]).is_canonical());
    }
}
