//! The fast model: sixteen-way predictions of half bytes, mixed online.
//!
//! Each context remembers, for every value of the next half byte, a small
//! state. Tables turn the states into evidence, weights that learn from every
//! symbol add the evidence up, and the sums become a distribution.

use super::{
    coder::{self, Coder, Collector, Decoder, Interval},
    contexts::{context, Context, History, Lengths, SOURCES},
    tables::{HIT, MATCH_CLASS, MATCH_EVIDENCE, MISS, RUN_STEP},
    vector::{TAG_MASK, TOTAL_BITS},
};
use std::marker::PhantomData;

/// Contexts whose evidence is learned directly, without states.
pub(super) const DIRECT: usize = 4;
pub(super) const STATES: usize = 32;
pub(super) const RUN_STATES: usize = 64;
/// Bytes that share one run of the entropy coder.
pub(super) const CHUNK_BYTES: usize = 1 << 16;

const HASH: u64 = 0x9e37_79b9_7f4a_7c15;
const HASH_BEGIN: u64 = 0xd6e8_feb8_6659_fd93;
const DITHER: u32 = 0x9e37_79b9;
/// Width of a symbol that takes everything but the one unit that each other
/// symbol keeps. Learning aims at this width, so that it ends at certainty.
const CERTAIN: i16 = ((1 << TOTAL_BITS) - 15) as u16 as i16;
/// Initial weight of every input, in 1/2^14.
const FIRST_WEIGHT: i16 = 5734;
/// A half byte that is not expected.
const NOTHING: usize = 16;
/// Shortest match, and shortest one that is kept after a wrong byte.
const MATCH_BEGIN: usize = 7;
const MATCH_KEEP: usize = 16;

/// Model choices of one frame.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub contexts: Vec<u8>,
    pub runs: Vec<u8>,
    pub direct: Vec<u8>,
    pub item: usize,
    pub row: usize,
    /// Evidence in 1/16 bit for both half bytes, every context and state.
    pub evidence: [Vec<[i8; STATES]>; 2],
    pub run_evidence: [Vec<[i8; RUN_STATES]>; 2],
}

impl Plan {
    fn contexts_of<const N: usize>(numbers: &[u8]) -> [Context; N] {
        std::array::from_fn(|i| context(numbers[i]).expect("a known context"))
    }

    fn history(&self) -> History {
        let numbers = [&self.contexts, &self.runs, &self.direct];
        let sources = numbers.into_iter().flatten().map(|&number| {
            let context = context(number).expect("a known context");
            context.source
        });
        let lengths = Lengths {
            item: self.item,
            row: self.row,
        };
        History::new(sources, lengths)
    }
}

/// What followed a context when it was last seen, and where.
#[derive(Clone, Copy, Default)]
struct Joined {
    run: u32,
    position: u32,
}

/// The position in earlier data that continues the current bytes.
#[derive(Clone, Copy, Default)]
struct Match {
    length: usize,
    position: usize,
    predicted: usize,
}

impl Match {
    /// Follow the match over `byte`, or begin at `found`.
    #[inline(always)]
    fn follow(self, byte: u8, found: Option<usize>) -> Self {
        let correct = self.length > 0 && self.predicted == usize::from(byte);
        let length = if correct {
            self.length + 1
        } else {
            usize::from(self.length >= MATCH_KEEP)
        };
        match found {
            Some(position) if length < MATCH_BEGIN => Match {
                length: MATCH_BEGIN,
                position,
                predicted: 0,
            },
            _ => Match {
                length: if length == 5 { MATCH_BEGIN } else { length },
                position: self.position + 1,
                predicted: 0,
            },
        }
    }
}

/// Offsets from the slot of a byte to the slots of its lower half. They are
/// distinct, and the upper halves that are most common stay within the cache
/// line of the first slot, which holds eight.
const CHILD: [usize; 16] = [5, 8, 3, 4, 6, 7, 1, 2, 16, 9, 10, 11, 12, 13, 14, 15];

macro_rules! model {
    ($name:ident, $vector:ident, $(#[$feature:meta])*) => {
        pub(super) mod $name {
            use super::*;
            use crate::fast::vector::$vector::{self as v, Bytes, Row, Words};

            /// The tables of a model, kept between frames.
            #[derive(Default)]
            pub struct Memory {
                slots: Vec<Bytes>,
                runs: Vec<u32>,
                joined: Vec<Joined>,
                rows: Vec<Row>,
            }

            /// `C` gives each direction of coding its own, fully inlined copy.
            struct Model<
                'a,
                C,
                const N: usize,
                const R: usize,
                const W: usize,
                const SLOTS: usize,
                const RUNS: usize,
                const ROWS: usize,
            > {
                slots: &'a mut [[Bytes; SLOTS]; N],
                runs: &'a mut [[u32; RUNS]; R],
                joined: &'a mut [Joined],
                rows: &'a mut [[Row; ROWS]; DIRECT],
                contexts: [Context; N],
                run_contexts: [Context; R],
                direct: [Context; DIRECT],
                evidence: [[[Bytes; 2]; N]; 2],
                run_evidence: [[[i8; RUN_STATES]; R]; 2],
                by_match: [[Words; W]; 16],
                by_last: [[Words; W]; 512],
                by_second: [[Words; W]; 512],
                hit: [Bytes; 2],
                miss: [Bytes; 2],
                masks: [Bytes; 17],
                outcomes: [Row; 16],
                history: History,
                matched: Match,
                dither: u32,
                starts: [u16; 17],
                coder: PhantomData<C>,
            }

            /// Where one byte is looked up.
            struct Places<const N: usize, const R: usize> {
                index: [usize; N],
                tag: [Bytes; N],
                row: [usize; DIRECT],
                run_index: [usize; R],
                run: [u32; R],
                /// Weights of both halves; the lower ones lack the upper half.
                last: [usize; 2],
                second: [usize; 2],
                class: usize,
            }

            struct Guess<const N: usize, const W: usize> {
                distribution: Row,
                /// The most likely symbol, only for decoding.
                leader: usize,
                states: [Bytes; N],
                evidence: [[Bytes; 8]; W],
            }

            $(#[$feature])*
            fn table(entries: &[u8; 32]) -> [Bytes; 2] {
                let half = |at: usize| v::bytes(std::array::from_fn(|i| entries[at + i]));
                [half(0), half(16)]
            }

            /// A cleared table of `N` parts.
            fn cleared<T: Copy, const PART: usize, const N: usize>(
                entries: &mut Vec<T>,
                empty: T,
            ) -> &mut [[T; PART]; N] {
                entries.clear();
                entries.resize(PART * N, empty);
                let (parts, _) = entries.as_chunks_mut();
                parts.try_into().expect("a whole number of parts")
            }

            impl<
                    'a,
                    C: Coder,
                    const N: usize,
                    const R: usize,
                    const W: usize,
                    const SLOTS: usize,
                    const RUNS: usize,
                    const ROWS: usize,
                > Model<'a, C, N, R, W, SLOTS, RUNS, ROWS>
            {
                $(#[$feature])*
                fn new(plan: &Plan, memory: &'a mut Memory, joins: usize) -> Self {
                    let zero = v::words([0; 8]);
                    let first = v::words([FIRST_WEIGHT; 8]);
                    let mut masks = [v::tag(0); 17];
                    let mut outcomes = [v::row([0; 16]); 16];
                    for symbol in 0..16 {
                        let hot = |i: usize| i == symbol;
                        masks[symbol] = v::bytes(std::array::from_fn(|i| if hot(i) { 255 } else { 0 }));
                        outcomes[symbol] = v::row(std::array::from_fn(|i| if hot(i) { CERTAIN } else { 1 }));
                    }
                    let mut evidence = [[[v::tag(0); 2]; N]; 2];
                    for half in 0..2 {
                        for i in 0..N {
                            evidence[half][i] = table(&plan.evidence[half][i].map(|x| x as u8));
                        }
                    }
                    memory.joined.clear();
                    memory.joined.resize(joins, Joined::default());
                    Model {
                        slots: cleared(&mut memory.slots, v::tag(0)),
                        runs: cleared(&mut memory.runs, 0),
                        joined: &mut memory.joined,
                        rows: cleared(&mut memory.rows, v::row([0; 16])),
                        contexts: Plan::contexts_of(&plan.contexts),
                        run_contexts: Plan::contexts_of(&plan.runs),
                        direct: Plan::contexts_of(&plan.direct),
                        evidence,
                        run_evidence: std::array::from_fn(|half| std::array::from_fn(|i| plan.run_evidence[half][i])),
                        by_match: [[first; W]; 16],
                        by_last: [[zero; W]; 512],
                        by_second: [[zero; W]; 512],
                        hit: table(&HIT),
                        miss: table(&MISS),
                        masks,
                        outcomes,
                        history: plan.history(),
                        matched: Match::default(),
                        dither: 0,
                        starts: [1 << TOTAL_BITS; 17],
                        coder: PhantomData,
                    }
                }

                /// Find everything that is known about the byte after `data`.
                #[inline]
                $(#[$feature])*
                fn begin(&mut self, data: &[u8]) -> Places<N, R> {
                    let mut sources = [0; SOURCES];
                    self.history.summarize(data, &mut sources);
                    let last = self.history.last() as usize;
                    let hash = |context: Context| {
                        let key = sources[usize::from(context.source) % SOURCES] & context.mask;
                        key.wrapping_mul(HASH).wrapping_add(HASH_BEGIN)
                    };
                    let mut places = Places {
                        index: [0; N],
                        tag: [v::tag(0); N],
                        row: [0; DIRECT],
                        run_index: [0; R],
                        run: [0; R],
                        last: [last & 0xff, 256 | last >> 4 & 15],
                        second: [last >> 8 & 0xff, 256 | last >> 12 & 15],
                        class: 0,
                    };
                    for i in 0..N {
                        let hash = hash(self.contexts[i]);
                        places.index[i] = (hash >> (64 - SLOTS.trailing_zeros())) as usize;
                        places.tag[i] = v::tag((hash >> 14) as u32 & TAG_MASK);
                    }
                    for i in 0..DIRECT {
                        let hash = hash(self.direct[i]);
                        places.row[i] = (hash >> (64 - ROWS.trailing_zeros())) as usize;
                    }
                    for i in 0..R {
                        let hash = hash(self.run_contexts[i]);
                        let (index, run) = if i == 0 {
                            let index = (hash >> (64 - self.joined.len().trailing_zeros())) as usize;
                            (index, self.joined[index].run)
                        } else {
                            let index = (hash >> (64 - RUNS.trailing_zeros())) as usize;
                            (index, self.runs[i][index])
                        };
                        let tag = (hash >> 24) as u32 & 0xffff;
                        places.run_index[i] = index;
                        places.run[i] = if run >> 16 == tag { run } else { tag << 16 };
                    }
                    let Match { length, position, .. } = self.matched;
                    self.matched.predicted = if length > 0 { usize::from(data[position]) } else { 0 };
                    places.class = usize::from(MATCH_CLASS[length.min(MATCH_CLASS.len() - 1)]) % 8;
                    places
                }

                /// The distribution of the upper or the lower half of a byte.
                #[inline]
                $(#[$feature])*
                fn predict<const HALF: usize>(&self, places: &Places<N, R>, upper: usize) -> Guess<N, W> {
                    let nothing = v::tag(0);
                    let mut states = [nothing; N];
                    let mut evidence = [[nothing; 8]; W];
                    for i in 0..N {
                        let slot = self.slots[i][places.index[i] % SLOTS];
                        states[i] = v::states(slot, places.tag[i]);
                        evidence[i / 8][i % 8] = v::lookup(&self.evidence[HALF][i], states[i]);
                    }
                    // The half of `byte` in question, if its other half fits.
                    let expected = |byte: usize| {
                        if HALF == 0 {
                            byte >> 4
                        } else if byte >> 4 == upper {
                            byte & 15
                        } else {
                            NOTHING
                        }
                    };
                    for i in 0..R {
                        let run = places.run[i] as usize;
                        let value = self.run_evidence[HALF][i][run % RUN_STATES];
                        let mask = self.masks[expected(run >> 8 & 0xff)];
                        evidence[(N + i) / 8][(N + i) % 8] = v::masked(mask, value);
                    }
                    let value = MATCH_EVIDENCE[self.matched.length.min(MATCH_EVIDENCE.len() - 1)];
                    let mask = self.masks[expected(self.matched.predicted)];
                    evidence[(N + R) / 8][(N + R) % 8] = v::masked(mask, value);

                    let [a, b, c] = self.selectors::<HALF>(places, upper);
                    let (a, b, c) = (&self.by_match[a], &self.by_last[b], &self.by_second[c]);
                    let mut sums = [v::row([0; 16]); 4];
                    for i in 0..DIRECT {
                        sums[0] = v::add_eighth(sums[0], self.rows[i][places.row[i] % ROWS]);
                    }
                    for j in 0..W {
                        let weights = v::add(v::add(a[j], b[j]), c[j]);
                        let e = &evidence[j];
                        let used = N + R + 1 - 8 * j;
                        sums[0] = v::add_product::<0>(sums[0], e[0], weights);
                        if used > 1 {
                            sums[1] = v::add_product::<1>(sums[1], e[1], weights);
                        }
                        if used > 2 {
                            sums[2] = v::add_product::<2>(sums[2], e[2], weights);
                        }
                        if used > 3 {
                            sums[3] = v::add_product::<3>(sums[3], e[3], weights);
                        }
                        if used > 4 {
                            sums[0] = v::add_product::<4>(sums[0], e[4], weights);
                        }
                        if used > 5 {
                            sums[1] = v::add_product::<5>(sums[1], e[5], weights);
                        }
                        if used > 6 {
                            sums[2] = v::add_product::<6>(sums[2], e[6], weights);
                        }
                        if used > 7 {
                            sums[3] = v::add_product::<7>(sums[3], e[7], weights);
                        }
                    }
                    let low = v::add_row(sums[0], sums[1]);
                    let high = v::add_row(sums[2], sums[3]);
                    let scores = v::add_row(low, high);
                    let distribution = v::distribution(scores);
                    let leader = if C::DECODES { v::leader(scores) } else { 0 };
                    Guess { distribution, leader, states, evidence }
                }

                /// Which weights of the three sets are in use.
                #[inline(always)]
                fn selectors<const HALF: usize>(&self, places: &Places<N, R>, upper: usize) -> [usize; 3] {
                    let class = places.class;
                    if HALF == 0 {
                        return [class, places.last[0], places.second[0]];
                    }
                    let fits = self.matched.predicted >> 4 == upper;
                    let upper = upper % 16 << 4;
                    [8 + if fits { class } else { 0 }, places.last[1] | upper, places.second[1] | upper]
                }

                #[inline]
                $(#[$feature])*
                fn learn<const HALF: usize>(&mut self, places: &Places<N, R>, guess: &Guess<N, W>, upper: usize, symbol: usize) {
                    self.dither = self.dither.wrapping_add(DITHER);
                    let dither = self.dither >> 16;
                    let gradient = v::gradient(guess.distribution, self.outcomes[symbol]);
                    let coarse = v::coarse(gradient, (dither >> 8) as i16);
                    let narrow = v::narrow(coarse);
                    let seen = self.masks[symbol];
                    for i in 0..N {
                        let states = guess.states[i];
                        let hit = v::lookup(&self.hit, states);
                        let miss = v::lookup(&self.miss, states);
                        self.slots[i][places.index[i] % SLOTS] = v::or(v::choose(seen, hit, miss), places.tag[i]);
                    }
                    let [a, b, c] = self.selectors::<HALF>(places, upper);
                    let (a, b, c) = (&mut self.by_match[a], &mut self.by_last[b], &mut self.by_second[c]);
                    for j in 0..W {
                        let step = v::step(v::agreement(&guess.evidence[j], narrow), (dither & 127) as i16);
                        a[j] = v::add(a[j], step);
                        b[j] = v::add(b[j], step);
                        c[j] = v::add(c[j], step);
                    }
                    for i in 0..DIRECT {
                        let row = &mut self.rows[i][places.row[i] % ROWS];
                        *row = v::add_row(*row, coarse);
                    }
                }

                /// Code the byte after `data`.
                #[inline]
                $(#[$feature])*
                fn byte(&mut self, data: &[u8], coder: &mut C) -> u8 {
                    let mut places = self.begin(data);
                    let guess = self.predict::<0>(&places, 0);
                    let upper = self.settle::<0>(&places, &guess, 0, coder);
                    self.descend(&mut places, upper);
                    let guess = self.predict::<1>(&places, upper);
                    let lower = self.settle::<1>(&places, &guess, upper, coder);
                    let byte = (upper << 4 | lower) as u8;
                    self.end(&places, byte, data.len());
                    byte
                }

                /// Code a symbol with its distribution and learn from it.
                #[inline]
                $(#[$feature])*
                fn settle<const HALF: usize>(
                    &mut self,
                    places: &Places<N, R>,
                    guess: &Guess<N, W>,
                    upper: usize,
                    coder: &mut C,
                ) -> usize {
                    let symbol = if C::DECODES {
                        let symbol = v::symbol(guess.distribution, coder.position());
                        // Going on with the likely symbol breaks the chain of
                        // dependent steps. The other branch must stay opaque,
                        // or the compiler merges both into one that waits.
                        if symbol == guess.leader {
                            guess.leader
                        } else {
                            std::hint::black_box(symbol)
                        }
                    } else {
                        coder.symbol()
                    } % 16;
                    v::store(guess.distribution, &mut self.starts);
                    self.learn::<HALF>(places, guess, upper, symbol);
                    let start = self.starts[symbol];
                    let width = self.starts[symbol + 1].wrapping_sub(start);
                    coder.advance(Interval { start, width });
                    symbol
                }

                /// Go on to the slots for the lower half of a byte.
                #[inline(always)]
                fn descend(&self, places: &mut Places<N, R>, upper: usize) {
                    let child = CHILD[upper] % SLOTS;
                    for i in 0..N {
                        places.index[i] ^= child;
                    }
                    let child = CHILD[upper] % ROWS;
                    for i in 0..DIRECT {
                        places.row[i] ^= child;
                    }
                }

                #[inline(always)]
                fn end(&mut self, places: &Places<N, R>, byte: u8, position: usize) {
                    let mut found = None;
                    for i in 0..R {
                        let run = places.run[i];
                        let state = run as usize % RUN_STATES;
                        let same = (run >> 8) as u8 == byte;
                        let state_next = u32::from(RUN_STEP[usize::from(same)][state]);
                        let next = run & 0xffff_0000 | u32::from(byte) << 8 | state_next;
                        let index = places.run_index[i];
                        if i == 0 {
                            let joined = &mut self.joined[index];
                            if same && state > 0 {
                                found = Some(joined.position as usize + 1);
                            }
                            *joined = Joined { run: next, position: position as u32 };
                        } else {
                            self.runs[i][index % RUNS] = next;
                        }
                    }
                    self.matched = self.matched.follow(byte, found);
                    self.history.append(byte, position + 1);
                }
            }

            /// Append the coded chunks of a frame to `output`.
            $(#[$feature])*
            pub fn encode<
                const N: usize,
                const R: usize,
                const W: usize,
                const SLOTS: usize,
                const RUNS: usize,
                const ROWS: usize,
            >(
                plan: &Plan,
                memory: &mut Memory,
                joins: usize,
                data: &[u8],
                output: &mut Vec<u8>,
            ) {
                let mut model = Model::<Collector, N, R, W, SLOTS, RUNS, ROWS>::new(plan, memory, joins);
                let mut words = Vec::new();
                let symbols = vec![Interval::default(); 2 * CHUNK_BYTES];
                let mut coder = Collector { byte: 0, symbols, next: 0 };
                let mut position = 0;
                while position < data.len() {
                    let end = data.len().min(position + CHUNK_BYTES);
                    coder.next = 0;
                    while position < end {
                        coder.byte = usize::from(data[position]);
                        model.byte(&data[..position], &mut coder);
                        position += 1;
                    }
                    let begin = output.len();
                    output.extend([0; 4]);
                    coder::encode(&coder.symbols[..coder.next], &mut words, output);
                    let length = (output.len() - begin - 4) as u32;
                    output[begin..begin + 4].copy_from_slice(&length.to_le_bytes());
                }
            }

            /// Fill `data` from its coded chunks, unless they are damaged.
            $(#[$feature])*
            pub fn decode<
                const N: usize,
                const R: usize,
                const W: usize,
                const SLOTS: usize,
                const RUNS: usize,
                const ROWS: usize,
            >(
                plan: &Plan,
                memory: &mut Memory,
                joins: usize,
                mut input: &[u8],
                data: &mut [u8],
            ) -> Option<()> {
                let mut model = Model::<Decoder, N, R, W, SLOTS, RUNS, ROWS>::new(plan, memory, joins);
                let mut position = 0;
                while position < data.len() {
                    let mut coder = Decoder::open(&mut input)?;
                    let end = data.len().min(position + CHUNK_BYTES);
                    while position < end {
                        let (before, after) = data.split_at_mut(position);
                        after[0] = model.byte(before, &mut coder);
                        position += 1;
                    }
                    if !coder.is_finished() {
                        return None;
                    }
                }
                input.is_empty().then_some(())
            }
        }
    };
}

model!(portable, portable,);
#[cfg(all(
    target_arch = "aarch64",
    target_feature = "neon",
    target_feature = "rdm"
))]
model!(neon, neon, #[target_feature(enable = "neon,rdm")]);
