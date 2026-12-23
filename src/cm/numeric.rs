//! A record frame read as fixed-width integers with learned linear prediction.
//!
//! Each sample is predicted from samples one item to the left, one row above
//! and in neighbouring channels. One of the three predictions comes from a
//! normalised least-mean-squares filter that keeps learning while coding.

use super::contexts::Trace;
use super::model::Shape;
use super::tables::quarter_log;

pub(super) const PREDICTORS: usize = 3;
/// Number of distinct values of [`Numeric::contexts`].
pub(super) const DISTANCES: usize = 1 << 15;
const FEATURES: usize = 16;
const CHANNELS: usize = Shape::MAX_ITEM;
const STEP_SHIFT: u32 = 17;
const ERROR_SHIFT: u32 = 3;
const WEIGHT_LIMIT: i64 = 1 << 20;

pub(super) struct Numeric {
    shape: Shape,
    /// Bytes of the current sample already coded, in their place values, and their number.
    known: u64,
    offset: usize,
    channel: usize,
    features: [i64; FEATURES],
    /// The learned, the planar and the previous-sample prediction.
    predictions: [u64; PREDICTORS],
    /// Quarter-octave logarithm of each prediction's running error.
    spread: [i32; PREDICTORS],
    weights: [[i32; FEATURES]; CHANNELS],
    errors: [[u64; PREDICTORS]; CHANNELS],
}

/// The low `bits` of a value as a signed integer.
#[inline(always)]
fn signed(value: u64, bits: u32) -> i64 {
    ((value << (64 - bits)) as i64) >> (64 - bits)
}

impl Numeric {
    pub(super) fn new() -> Self {
        Numeric {
            shape: Shape::default(),
            known: 0,
            offset: 0,
            channel: 0,
            features: [0; FEATURES],
            predictions: [0; PREDICTORS],
            spread: [0; PREDICTORS],
            weights: [[0; FEATURES]; CHANNELS],
            errors: [[0; PREDICTORS]; CHANNELS],
        }
    }

    /// Adopt a frame's structure. Learned state survives only an unchanged structure.
    pub(super) fn begin(&mut self, shape: Shape, trace: &Trace) {
        if self.shape != shape {
            self.shape = shape;
            let mut initial = [0; FEATURES];
            if shape.row > 0 {
                initial[8] = 49_152;
            }
            self.weights = [initial; CHANNELS];
            self.errors = [[16 << 8; PREDICTORS]; CHANNELS];
        }
        self.known = 0;
        self.offset = 0;
        self.predict(trace);
    }

    /// Account for the byte just appended to the trace.
    pub(super) fn advance(&mut self, trace: &Trace, byte: u8) {
        self.known |= u64::from(byte) << self.place();
        self.offset += 1;
        if self.offset == self.width() {
            self.learn(self.known);
            self.known = 0;
            self.offset = 0;
            self.predict(trace);
        }
    }

    fn width(&self) -> usize {
        1 << self.shape.width_log
    }

    fn bits(&self) -> u32 {
        8 << self.shape.width_log
    }

    /// Wide samples lose low bits in the filter so that its products stay in range.
    fn scale(&self) -> u32 {
        self.bits().saturating_sub(24)
    }

    /// Place value, in bits, of the next byte of the current sample.
    #[inline(always)]
    fn place(&self) -> u32 {
        let index = if self.shape.big_endian {
            self.width() - 1 - self.offset
        } else {
            self.offset
        };
        8 * index as u32
    }

    fn learn(&mut self, sample: u64) {
        let (bits, scale) = (self.bits(), self.scale());
        let miss = |prediction: u64| signed(sample.wrapping_sub(prediction), bits);
        for (error, prediction) in self.errors[self.channel].iter_mut().zip(self.predictions) {
            let size = (miss(prediction).unsigned_abs() << 8) as i64;
            *error = (*error as i64 + ((size - *error as i64) >> ERROR_SHIFT)) as u64;
        }

        let miss = miss(self.predictions[0]) >> scale;
        let power = 256 + self.features.iter().map(|x| x * x).sum::<i64>();
        let size = (miss.abs() << 28) / power;
        let step = if miss < 0 { -size } else { size };
        for (weight, feature) in self.weights[self.channel].iter_mut().zip(self.features) {
            let change = (feature * step + (1 << (STEP_SHIFT - 1))) >> STEP_SHIFT;
            *weight = (i64::from(*weight) + change).clamp(-WEIGHT_LIMIT, WEIGHT_LIMIT) as i32;
        }
    }

    /// Predict the sample that starts at the current position.
    fn predict(&mut self, trace: &Trace) {
        let (width, bits, scale) = (self.width(), self.bits(), self.scale());
        let Shape { item, row, .. } = self.shape;
        let start = trace.position();
        self.channel = (start % item as u64) as usize / width;

        // The sample a distance back, or zero before the beginning.
        let back = |distance: usize| {
            let distance = distance as u64;
            if distance > start {
                return 0;
            }
            (0..width).fold(0, |sample, index| {
                let index = if self.shape.big_endian {
                    index
                } else {
                    width - 1 - index
                };
                sample << 8 | u64::from(trace.at(start - distance + index as u64))
            })
        };
        let change = |a: u64, b: u64| signed(a.wrapping_sub(b), bits) >> scale;

        let mut features = [0; FEATURES];
        let left = back(item);
        let mut nearer = left;
        for (index, feature) in features[..8].iter_mut().enumerate() {
            let farther = back((index + 2) * item);
            *feature = change(nearer, farther);
            nearer = farther;
        }
        let mut planar = left.wrapping_mul(2).wrapping_sub(back(2 * item));
        if row > 0 {
            let (up, up_left) = (back(row), back(row + item));
            let up_right = if row > item { back(row - item) } else { 0 };
            features[8] = change(up, up_left);
            features[9] = change(up, left);
            features[10] = change(up_right, up);
            features[11] = change(up, back(2 * row));
            planar = left.wrapping_add(up).wrapping_sub(up_left);
        }
        for channel in 1..=2 {
            let distance = channel * width;
            if item > distance {
                let near = back(distance);
                features[10 + 2 * channel] = change(near, back(distance + item));
                if row > 0 {
                    features[11 + 2 * channel] = change(near, back(distance + row));
                }
            }
        }

        let weighted: i64 = features
            .iter()
            .zip(self.weights[self.channel])
            .map(|(feature, weight)| feature * i64::from(weight))
            .sum();
        let learned = left.wrapping_add((((weighted + (1 << 15)) >> 16) << scale) as u64);
        self.features = features;
        self.predictions = [learned, planar, left];
        self.spread = self.errors[self.channel].map(quarter_log);
    }

    /// Context of each prediction for the next bit, and the learned prediction's sharpness.
    ///
    /// A context joins the distance from the prediction to the midpoint of the
    /// remaining interval, the width of that interval, both relative to the
    /// running error, and the place of the bit in its sample.
    #[inline(always)]
    pub(super) fn contexts(&self, partial: usize, bit: usize) -> ([usize; PREDICTORS], usize) {
        let place = self.place();
        let modulus = if self.shape.big_endian {
            self.bits()
        } else {
            place + 8
        };
        let middle = ((partial as u64) << 1 | 1) << (7 - bit) & 255;
        let midpoint = self.known + (middle << place);
        let width = 4 * (15 - bit as i32 + place as i32);
        let wide = self
            .spread
            .map(|spread| ((width - spread + 16) >> 1).clamp(0, 15) as usize);
        let contexts = std::array::from_fn(|index| {
            let distance = signed(self.predictions[index].wrapping_sub(midpoint), modulus);
            let near = quarter_log(distance.unsigned_abs() << 8) - self.spread[index] + 14;
            usize::from(distance < 0) << 14
                | (near.clamp(0, 31) as usize) << 9
                | wide[index] << 5
                | self.offset << 3
                | bit
        });
        (contexts, wide[0])
    }
}

#[cfg(test)]
mod tests {
    use super::Numeric;
    use crate::cm::contexts::Trace;
    use crate::cm::model::{Mode, Shape};

    #[test]
    fn the_filter_learns_a_steady_oscillation_in_both_byte_orders() {
        for big_endian in [false, true] {
            let shape = Shape {
                mode: Mode::Record,
                item: 2,
                width_log: 1,
                big_endian,
                ..Shape::default()
            };
            let mut trace = Trace::new(1 << 14);
            let mut numeric = Numeric::new();
            numeric.begin(shape, &trace);
            let mut misses = [0.0, 0.0];
            for index in 0..4_000 {
                let sample = (f64::from(index) * 0.3).sin() * 9_000.0;
                for (miss, prediction) in misses.iter_mut().zip([0, 2]) {
                    let predicted = numeric.predictions[prediction] as i16;
                    if index >= 3_000 {
                        *miss += (f64::from(predicted) - sample).abs();
                    }
                }
                let sample = sample as i16;
                let bytes = if big_endian {
                    sample.to_be_bytes()
                } else {
                    sample.to_le_bytes()
                };
                for byte in bytes {
                    trace.append(byte);
                    numeric.advance(&trace, byte);
                }
            }
            assert!(misses[0] * 20.0 < misses[1], "{misses:?}");
        }
    }

    #[test]
    fn every_context_stays_in_range() {
        let mut trace = Trace::new(1 << 14);
        for width_log in 0..=Shape::MAX_WIDTH_LOG {
            for big_endian in [false, true] {
                let shape = Shape {
                    mode: Mode::Record,
                    item: 4,
                    row: 64,
                    width_log,
                    big_endian,
                };
                let mut numeric = Numeric::new();
                numeric.begin(shape, &trace);
                for index in 0..4_096u32 {
                    let byte = (index.wrapping_mul(2_654_435_761) >> 24) as u8;
                    for bit in 0..8 {
                        let partial = (usize::from(byte) | 256) >> (8 - bit);
                        let (contexts, sharpness) = numeric.contexts(partial, bit);
                        assert!(contexts.iter().all(|&context| context < super::DISTANCES));
                        assert!(sharpness < 16);
                    }
                    trace.append(byte);
                    numeric.advance(&trace, byte);
                }
            }
        }
    }
}
