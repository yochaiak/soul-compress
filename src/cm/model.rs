//! The online model: sixteen hashed contexts per set, mixed by learned weights.
//!
//! Written from published descriptions of logistic mixing, indirect context
//! models and secondary estimation (Mahoney), context modelling (Cleary and
//! Witten) and least-mean-squares adaptation (Widrow and Hoff). All state is
//! integer and starts from fixed values.

use super::contexts::{Trace, SETS};
use super::matching::Match;
use super::numeric::{self, Numeric};
use super::tables::{hash, spread, Adaptive, Refinement, Tables, LOGIT_LIMIT, TABLES};
use std::ops::RangeInclusive;

pub(super) const CONTEXTS: usize = 16;

/// Mixer inputs: four from every context, then these groups in order. The
/// rest of the array is padding that stays zero.
const DIRECT: usize = 4 * CONTEXTS;
const MATCHES: usize = DIRECT + 3;
const BIAS: usize = MATCHES + 2;
const NUMERIC: usize = BIAS + 1;
const INPUTS: usize = (NUMERIC + numeric::PREDICTORS).next_multiple_of(4);

/// Selectable weight vectors of the five first-layer mixers, laid end to end.
const MIXERS: usize = 5;
const VECTORS: [usize; MIXERS] = [256, 256, 6 * 64, 6 * 256, 4096];
const FIRST_VECTORS: [usize; MIXERS] = {
    let mut first = [0; MIXERS];
    let mut mixer = 1;
    while mixer < MIXERS {
        first[mixer] = first[mixer - 1] + VECTORS[mixer - 1];
        mixer += 1;
    }
    first
};
const ALL_VECTORS: usize = FIRST_VECTORS[MIXERS - 1] + VECTORS[MIXERS - 1];

/// A weight of one, and the largest magnitude of a weight.
const ONE: i32 = 1 << 20;
const WEIGHT_LIMIT: i32 = 8 * ONE;

const FAST_LIMIT: u32 = 255;
const SLOW_LIMIT: u32 = 1000;

const PAIR_LINES: usize = 1 << 14;
const PAIR_SALT: u64 = 98;
const REFINEMENT_SALT: u64 = 99;
const NIBBLE_SALT: u64 = 64;

/// Context lengths of the two match models.
const MATCH_MINIMUMS: [u32; 2] = [8, 4];

pub(super) const MEMORY_EXPONENTS: RangeInclusive<u8> = 8..=19;
const TRIAL_EXPONENT: u8 = 12;

/// Smallest exponent whose tables suit the input, capped by the level.
pub(super) fn memory_exponent(level: u8, input_bytes: Option<u64>) -> u8 {
    let cap = MEMORY_EXPONENTS.end() - (super::Options::MAX_LEVEL - level);
    let wanted = input_bytes.map_or(u64::MAX, |bytes| bytes.saturating_mul(8) / 5);
    (*MEMORY_EXPONENTS.start()..cap)
        .find(|&exponent| 1 << exponent >= wanted)
        .unwrap_or(cap)
}

/// Bytes in the tables that grow with the memory exponent.
pub(super) fn table_bytes(memory: u8) -> u64 {
    let histories = 5 * size_of::<Bucket>() as u64;
    let window = 64;
    let indexes = MATCH_MINIMUMS.len() as u64 * 4 * size_of::<u32>() as u64;
    (histories + window + indexes) << memory
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Text,
    Binary,
    Record,
}

impl Mode {
    pub(super) fn from_code(code: u8) -> Option<Self> {
        [Mode::Text, Mode::Binary, Mode::Record]
            .get(usize::from(code))
            .copied()
    }
}

/// One frame's context set and, for records, its transmitted structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) mode: Mode,
    /// Bytes from one item to the next, and from one row to the next or zero.
    pub(super) item: usize,
    pub(super) row: usize,
    /// Base-two logarithm of the bytes in one numeric sample, and its byte order.
    pub(super) width_log: u32,
    pub(super) big_endian: bool,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            mode: Mode::Text,
            item: 1,
            row: 0,
            width_log: 0,
            big_endian: false,
        }
    }
}

impl Shape {
    pub(super) const MAX_ITEM: usize = 32;
    pub(super) const MAX_WIDTH_LOG: u32 = 2;
    const MAX_ROW: usize = 65_535;

    pub(super) fn is_valid(&self) -> bool {
        match self.mode {
            Mode::Record => {
                (1..=Shape::MAX_ITEM).contains(&self.item)
                    && self.row <= Shape::MAX_ROW
                    && self.width_log <= Shape::MAX_WIDTH_LOG
                    && self.item.is_multiple_of(1 << self.width_log)
                    && (self.width_log > 0 || !self.big_endian)
            }
            mode => {
                *self
                    == Shape {
                        mode,
                        ..Shape::default()
                    }
            }
        }
    }
}

/// Weights and context statistics that belong to one context set.
struct Bank {
    first: Vec<[i32; INPUTS]>,
    last: [[i32; MIXERS]; 256],
    fast: [[Adaptive; 256]; CONTEXTS],
    /// Slowly adapting statistics, separate for each bit of the byte.
    slow: [[[Adaptive; 256]; CONTEXTS]; 8],
}

impl Bank {
    fn new(mode: Mode, tables: &Tables) -> Box<Self> {
        let mut initial = [0; INPUTS];
        initial[..CONTEXTS].fill(ONE / 16);
        initial[2 * CONTEXTS..3 * CONTEXTS].fill(ONE / 32);
        initial[DIRECT..MATCHES].copy_from_slice(&[ONE / 16, 0, ONE / 32]);
        initial[MATCHES..BIAS].copy_from_slice(&[3 * ONE / 16, ONE / 16]);
        if mode == Mode::Record {
            let numeric = [3 * ONE / 16, 3 * ONE / 32, ONE / 16];
            initial[NUMERIC..][..numeric.len()].copy_from_slice(&numeric);
        }
        Box::new(Bank {
            first: vec![initial; ALL_VECTORS],
            last: [[ONE / MIXERS as i32; MIXERS]; 256],
            fast: [tables.prior; CONTEXTS],
            slow: [[tables.prior; CONTEXTS]; 8],
        })
    }
}

/// Four slots, each a check byte and the fifteen bit histories below one context and nibble.
#[repr(align(64))]
#[derive(Clone)]
struct Bucket([u128; 4]);

/// The hashed table of bit histories, with the sixteen slots in use held outside it.
struct Histories {
    buckets: Vec<Bucket>,
    places: [(usize, usize); CONTEXTS],
    slots: [[u8; 16]; CONTEXTS],
}

impl Histories {
    fn new(buckets: usize) -> Self {
        Histories {
            buckets: vec![Bucket([0; 4]); buckets],
            places: [(0, 0); CONTEXTS],
            slots: [[0; 16]; CONTEXTS],
        }
    }

    fn load(&mut self, hashes: &[u32; CONTEXTS]) {
        let count = self.buckets.len() as u64;
        let place = |hash: u32| ((u64::from(hash) * count) >> 32) as usize;
        // Touching every bucket first lets the memory system fetch them together.
        let touched = hashes
            .iter()
            .fold(0, |all, &hash| all | self.buckets[place(hash)].0[0] as u8);
        std::hint::black_box(touched);
        for (index, &hash) in hashes.iter().enumerate() {
            let bucket = &mut self.buckets[place(hash)].0;
            let check = spread(u64::from(hash), 8) as u8;
            let way = match bucket.iter().position(|&slot| slot as u8 == check) {
                Some(way) => way,
                None => {
                    // States are ordered by evidence, so the lowest first history is the
                    // least used slot.
                    let evidence = bucket.map(|slot| (slot >> 8) as u8);
                    let mut way = 0;
                    for candidate in 1..4 {
                        if evidence[candidate] < evidence[way] {
                            way = candidate;
                        }
                    }
                    bucket[way] = u128::from(check);
                    way
                }
            };
            self.places[index] = (place(hash), way);
            self.slots[index] = bucket[way].to_le_bytes();
        }
    }

    fn store(&mut self) {
        for (slot, (bucket, way)) in self.slots.iter().zip(self.places) {
            self.buckets[bucket].0[way & 3] = u128::from_le_bytes(*slot);
        }
    }
}

pub(super) struct Model {
    tables: &'static Tables,
    shape: Shape,
    trace: Trace,
    histories: Histories,
    banks: [Option<Box<Bank>>; 3],
    matches: [Match; 2],
    numeric: Numeric,
    distances: Vec<[Adaptive; numeric::PREDICTORS]>,
    order_0: [Adaptive; 256],
    order_1: Vec<Adaptive>,
    pairs: Vec<[Adaptive; 16]>,
    refinements: [Refinement; 3],
    hashed_refinements: usize,
}

/// Where the model stands inside the byte being coded.
#[derive(Clone, Copy)]
struct Cursor {
    /// Bits already known, below a leading one.
    partial: usize,
    bit: usize,
    /// Index of the current history in its slot: known bits of the nibble below a leading one.
    node: usize,
    pair_line: usize,
    rate: i64,
}

/// What a prediction used, kept for the update that follows it.
struct Prediction {
    inputs: [i32; INPUTS],
    distances: [usize; numeric::PREDICTORS],
    vectors: [usize; MIXERS],
    outputs: [i32; MIXERS],
    mixed: i32,
    probability: u32,
}

impl Model {
    pub(super) fn new(memory: u8) -> Self {
        Model::with_sizes(memory, 65_536)
    }

    /// A small model with the same behaviour, for choosing structures.
    pub(super) fn for_trial() -> Self {
        Model::with_sizes(TRIAL_EXPONENT, 4096)
    }

    fn with_sizes(memory: u8, hashed_refinements: usize) -> Self {
        let tables = &*TABLES;
        Model {
            tables,
            shape: Shape::default(),
            trace: Trace::new(64 << memory),
            histories: Histories::new(5 << memory),
            banks: [None, None, None],
            matches: MATCH_MINIMUMS.map(|minimum| Match::new(memory + 2, minimum)),
            numeric: Numeric::new(),
            distances: vec![[Adaptive::EVEN; numeric::PREDICTORS]; numeric::DISTANCES],
            order_0: [Adaptive::EVEN; 256],
            order_1: vec![Adaptive::EVEN; 65_536],
            pairs: vec![[Adaptive::EVEN; 16]; PAIR_LINES],
            refinements: [256, 65_536, hashed_refinements]
                .map(|contexts| Refinement::new(contexts, tables)),
            hashed_refinements,
        }
    }

    /// Adopt the context set and the structure of the frame that follows.
    pub(super) fn begin(&mut self, shape: Shape) {
        self.shape = shape;
        self.banks[shape.mode as usize].get_or_insert_with(|| Bank::new(shape.mode, self.tables));
        if shape.mode == Mode::Record {
            self.numeric.begin(shape, &self.trace);
        }
    }

    /// Code one byte and learn from it. For each of its bits, most significant
    /// first, `coder` receives the probability of a one in 1/65536 and returns the bit.
    #[inline]
    pub(super) fn code(&mut self, mut coder: impl FnMut(u32) -> bool) -> u8 {
        let hashes = self.trace.hashes(
            &SETS[self.shape.mode as usize],
            self.shape,
            self.matches[0].expected(),
        );
        self.histories.load(&hashes);
        let position = self.trace.position() as i64;
        let mut cursor = Cursor {
            partial: 1,
            bit: 0,
            node: 1,
            pair_line: self.pair_line(1),
            rate: 1400 + 6000 * 4096 / (4096 + position),
        };
        for bit in 0..8 {
            cursor.bit = bit;
            if bit == 4 {
                self.histories.store();
                let salt = NIBBLE_SALT + cursor.partial as u64;
                let hashes = hashes.map(|context| hash(u64::from(context), salt));
                self.histories.load(&hashes);
                cursor.pair_line = self.pair_line(cursor.partial);
                cursor.node = 1;
            }
            let prediction = self.predict(cursor);
            let one = coder(prediction.probability);
            self.update(cursor, &prediction, one);
            cursor.partial = cursor.partial << 1 | usize::from(one);
            cursor.node = cursor.node << 1 | usize::from(one);
        }
        self.histories.store();

        let byte = cursor.partial as u8;
        self.trace.append(byte);
        if self.shape.mode == Mode::Record {
            self.numeric.advance(&self.trace, byte);
        }
        for matching in &mut self.matches {
            matching.advance(&self.trace, byte);
        }
        byte
    }

    fn pair_line(&self, partial: usize) -> usize {
        let pair = (self.trace.recent() & 0xffff) << 8 | partial as u64;
        hash(pair, PAIR_SALT) as usize % PAIR_LINES
    }

    #[inline(always)]
    fn predict(&mut self, cursor: Cursor) -> Prediction {
        let tables = self.tables;
        let bank = self.banks[self.shape.mode as usize]
            .as_deref()
            .expect("a frame has begun");
        let Cursor {
            partial, bit, node, ..
        } = cursor;
        let [last, second] = [0, 8].map(|shift| self.trace.recent() as usize >> shift & 0xff);

        let mut inputs = [0; INPUTS];
        let mut known = 0;
        let slow = &bank.slow[bit & 7];
        for index in 0..CONTEXTS {
            let state = usize::from(self.histories.slots[index][node & 15]);
            // A context that has never been seen abstains. Masking avoids a branch
            // that would be hard to predict.
            let seen = -i32::from(state != 0);
            known += usize::from(state != 0 && index < 5);
            let fast = bank.fast[index][state];
            let logit = fast.logit(tables) & seen;
            inputs[index] = logit;
            inputs[CONTEXTS + index] = fast.lean() & seen;
            inputs[2 * CONTEXTS + index] = logit & tables.one_sided[state];
            inputs[3 * CONTEXTS + index] = slow[index][state].logit(tables) & seen;
        }
        inputs[DIRECT] = self.order_0[partial & 255].logit(tables);
        inputs[DIRECT + 1] = self.order_1[last << 8 | partial & 255].logit(tables);
        inputs[DIRECT + 2] = self.pairs[cursor.pair_line][node & 15].logit(tables);
        let [long, short] = &mut self.matches;
        let (long, confidence) = long.predict(partial, bit, tables);
        inputs[MATCHES] = long;
        inputs[MATCHES + 1] = short.predict(partial, bit, tables).0;
        inputs[BIAS] = 256;

        let mut distances = [0; numeric::PREDICTORS];
        let mut detail = self.trace.recent_classes();
        if self.shape.mode == Mode::Record {
            let (contexts, sharpness) = self.numeric.contexts(partial, bit);
            for (index, &context) in contexts.iter().enumerate() {
                inputs[NUMERIC + index] = self.distances[context][index].logit(tables);
            }
            distances = contexts;
            detail = sharpness << 3 | bit;
        }

        let mut vectors = FIRST_VECTORS;
        let selectors = [
            partial & 255,
            last,
            known << 6 | confidence << 3 | bit,
            known << 8 | second,
            detail,
        ];
        let mut outputs = [0; MIXERS];
        let mut sum = 0;
        for index in 0..MIXERS {
            vectors[index] += selectors[index];
            outputs[index] = dot(&inputs, &bank.first[vectors[index]]);
            sum += i64::from(outputs[index]) * i64::from(bank.last[partial & 255][index]);
        }
        let mixed = ((sum >> 20) as i32).clamp(-LOGIT_LIMIT, LOGIT_LIMIT);

        let pair = (self.trace.recent() & 0xffff) << 8 | partial as u64;
        let hashed = hash(pair, REFINEMENT_SALT) as usize >> 16 & (self.hashed_refinements - 1);
        let [by_partial, by_last, by_pair] = &mut self.refinements;
        let probability = tables.squash(mixed)
            + by_partial.refine(mixed, partial & 255)
            + by_last.refine(mixed, last << 8 | partial & 255)
            + by_pair.refine(mixed, hashed);
        Prediction {
            inputs,
            distances,
            vectors,
            outputs,
            mixed,
            probability: ((probability + 2) >> 2).clamp(1, 65_535) as u32,
        }
    }

    #[inline(always)]
    fn update(&mut self, cursor: Cursor, prediction: &Prediction, one: bool) {
        let tables = self.tables;
        let bank = self.banks[self.shape.mode as usize]
            .as_deref_mut()
            .expect("a frame has begun");
        let Cursor {
            partial, bit, node, ..
        } = cursor;
        let last = self.trace.recent() as usize & 0xff;

        for index in 0..CONTEXTS {
            let history = &mut self.histories.slots[index][node & 15];
            let state = usize::from(*history);
            bank.fast[index][state].update(one, FAST_LIMIT, tables);
            bank.slow[bit & 7][index][state].update(one, SLOW_LIMIT, tables);
            *history = tables.next[state][usize::from(one)];
        }
        self.order_0[partial & 255].update(one, FAST_LIMIT, tables);
        self.order_1[last << 8 | partial & 255].update(one, FAST_LIMIT, tables);
        self.pairs[cursor.pair_line][node & 15].update(one, FAST_LIMIT, tables);
        for matching in &mut self.matches {
            matching.update(one, tables);
        }
        if self.shape.mode == Mode::Record {
            for (index, &context) in prediction.distances.iter().enumerate() {
                self.distances[context][index].update(one, SLOW_LIMIT, tables);
            }
        }
        for refinement in &mut self.refinements {
            refinement.update(one, tables);
        }

        let target = i32::from(one) << 16;
        let last_weights = &mut bank.last[partial & 255];
        let error = ((target - tables.squash(prediction.mixed)) * 600) >> 10;
        for (weight, output) in last_weights.iter_mut().zip(prediction.outputs) {
            *weight = learned(*weight, output, error);
        }

        // Dividing by the energy of the inputs keeps the step size stable.
        let power: i32 = prediction
            .inputs
            .iter()
            .map(|input| (input * input) >> 10)
            .sum();
        let rate = (cursor.rate * 80_000 / (20_000 + i64::from(power))).min(8000);
        for (vector, output) in prediction.vectors.into_iter().zip(prediction.outputs) {
            let error = ((i64::from(target - tables.squash(output)) * rate) >> 10) as i32;
            for (weight, input) in bank.first[vector].iter_mut().zip(prediction.inputs) {
                *weight = learned(*weight, input, error);
            }
        }
    }
}

/// Weighted sum of the inputs as a logit.
#[inline(always)]
fn dot(inputs: &[i32; INPUTS], weights: &[i32; INPUTS]) -> i32 {
    let sum: i32 = inputs
        .iter()
        .zip(weights)
        .map(|(input, weight)| (input * (weight >> 4)) >> 8)
        .sum();
    (sum >> 8).clamp(-LOGIT_LIMIT, LOGIT_LIMIT)
}

/// A weight moved along its input in proportion to the error.
#[inline(always)]
fn learned(weight: i32, input: i32, error: i32) -> i32 {
    (weight + ((input * error + (1 << 13)) >> 14)).clamp(-WEIGHT_LIMIT, WEIGHT_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::{memory_exponent, table_bytes, Mode, Model, Shape, FIRST_VECTORS, VECTORS};

    /// Total cost, in bits, of coding the bytes under one shape.
    fn cost(bytes: &[u8], shape: Shape) -> f64 {
        let mut model = Model::for_trial();
        model.begin(shape);
        let mut bits = 0.0;
        for &byte in bytes {
            let mut shift = 8;
            let coded = model.code(|probability| {
                shift -= 1;
                let bit = byte >> shift & 1 == 1;
                let share = f64::from(probability) / 65_536.0;
                bits -= if bit { share } else { 1.0 - share }.log2();
                bit
            });
            assert_eq!(coded, byte);
        }
        bits
    }

    #[test]
    fn weight_vectors_are_disjoint() {
        for mixer in 1..FIRST_VECTORS.len() {
            assert_eq!(
                FIRST_VECTORS[mixer],
                FIRST_VECTORS[mixer - 1] + VECTORS[mixer - 1]
            );
        }
    }

    #[test]
    fn memory_follows_the_input_and_the_level() {
        assert_eq!(memory_exponent(4, None), 19);
        assert_eq!(memory_exponent(1, None), 16);
        assert_eq!(memory_exponent(4, Some(0)), 8);
        assert_eq!(memory_exponent(4, Some(160)), 8);
        assert_eq!(memory_exponent(4, Some(162)), 9);
        assert_eq!(memory_exponent(4, Some(u64::MAX)), 19);
        assert_eq!(memory_exponent(2, Some(1 << 30)), 17);
        assert_eq!(table_bytes(19), (160 + 32 + 16) << 20);
    }

    #[test]
    fn the_model_learns_repetition_and_never_expands_noise_much() {
        let repeated: Vec<u8> = b"the quick brown fox "
            .iter()
            .copied()
            .cycle()
            .take(8_000)
            .collect();
        assert!(cost(&repeated, Shape::default()) < 1_200.0);

        let mut state = 1u32;
        let noise: Vec<u8> = (0..8_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 24) as u8
            })
            .collect();
        for mode in [Mode::Text, Mode::Binary, Mode::Record] {
            let shape = Shape {
                mode,
                ..Shape::default()
            };
            assert!(cost(&noise, shape) < 64_000.0 * 1.04);
        }
    }

    #[test]
    fn shapes_outside_the_format_are_invalid() {
        let record = Shape {
            mode: Mode::Record,
            item: 4,
            row: 512,
            width_log: 1,
            big_endian: true,
        };
        assert!(record.is_valid());
        for shape in [
            Shape { item: 0, ..record },
            Shape { item: 3, ..record },
            Shape { item: 34, ..record },
            Shape {
                row: 65_536,
                ..record
            },
            Shape {
                width_log: 3,
                item: 8,
                ..record
            },
            Shape {
                width_log: 0,
                ..record
            },
            Shape {
                mode: Mode::Text,
                ..record
            },
        ] {
            assert!(!shape.is_valid(), "{shape:?}");
        }
    }
}
