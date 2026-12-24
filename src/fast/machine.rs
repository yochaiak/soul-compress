//! The two sizes of the model, on the instructions of this processor.

use super::model;
use super::plan::Plan;

#[cfg(target_arch = "x86_64")]
use model::avx2;
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
use model::neon as usual;
#[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
use model::portable as usual;

/// The tables of the model, kept between frames.
#[derive(Default)]
pub(super) struct Memory {
    usual: usual::Memory,
    #[cfg(target_arch = "x86_64")]
    avx2: avx2::Memory,
}

/// Whether this processor has all that the AVX2 implementation needs.
#[cfg(target_arch = "x86_64")]
fn has_avx2() -> bool {
    is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
}

/// How many contexts the model has, and how large their tables are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Size {
    Small,
    Large,
}

/// Call a function with the parameters of the model: contexts, runs, vectors
/// of weights, and the entries for each context, run and direct context and
/// for the matches.
macro_rules! sized {
    ($size:expr, $module:ident::$function:ident $arguments:tt) => {
        match $size {
            Size::Small => sized!($module::$function, 8, 3, 2, 15, 16, 13, 20, $arguments),
            Size::Large => sized!($module::$function, 16, 7, 3, 17, 16, 14, 21, $arguments),
        }
    };
    ($module:ident::$function:ident, $n:literal, $r:literal, $w:literal, $slots:literal,
     $runs:literal, $rows:literal, $joins:literal, $arguments:tt) => {
        $module::$function::<
            $n,
            $r,
            $w,
            { 1 << $slots },
            { 1 << $runs },
            { 1 << $rows },
            { 1 << $joins },
        > $arguments
    };
}

impl Size {
    pub(super) fn contexts(self) -> usize {
        match self {
            Size::Small => 8,
            Size::Large => 16,
        }
    }

    pub(super) fn runs(self) -> usize {
        match self {
            Size::Small => 3,
            Size::Large => 7,
        }
    }

    /// Bytes of all tables of the model.
    pub(super) fn table_bytes(self) -> u64 {
        sized!(self, model::table_bytes()) as u64
    }

    fn of(plan: &Plan) -> Self {
        if plan.contexts.len() == Size::Small.contexts() {
            Size::Small
        } else {
            Size::Large
        }
    }
}

/// Append the coded chunks of `data`, or copies of those marked in `stored`.
#[allow(unsafe_code, unused_unsafe)]
pub(super) fn encode(
    plan: &Plan,
    memory: &mut Memory,
    stored: &[bool],
    data: &[u8],
    output: &mut Vec<u8>,
) {
    let size = Size::of(plan);
    #[cfg(target_arch = "x86_64")]
    if has_avx2() {
        let memory = &mut memory.avx2;
        // SAFETY: the processor has the instructions.
        return unsafe { sized!(size, avx2::encode(plan, memory, stored, data, output)) };
    }
    let memory = &mut memory.usual;
    // SAFETY: at most NEON is required, and only where the target always has it.
    unsafe { sized!(size, usual::encode(plan, memory, stored, data, output)) }
}

/// Fill `data` from the coded chunks in `input`, unless they are damaged.
#[allow(unsafe_code, unused_unsafe)]
pub(super) fn decode(
    plan: &Plan,
    memory: &mut Memory,
    input: &[u8],
    data: &mut [u8],
) -> Option<()> {
    let size = Size::of(plan);
    #[cfg(target_arch = "x86_64")]
    if has_avx2() {
        let memory = &mut memory.avx2;
        // SAFETY: the processor has the instructions.
        return unsafe { sized!(size, avx2::decode(plan, memory, input, data)) };
    }
    let memory = &mut memory.usual;
    // SAFETY: as in `encode`.
    unsafe { sized!(size, usual::decode(plan, memory, input, data)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fast::contexts::context;
    use model::portable;

    /// Text, rows of numbers, runs and noise, so that all parts take part.
    fn data(len: usize, seed: u32) -> Vec<u8> {
        let mut noise = seed | 1;
        let mut output = Vec::new();
        while output.len() < len {
            noise = noise.wrapping_mul(0x915f_77f5).wrapping_add(0x3c6e_f35f);
            let value = noise >> 8;
            match noise >> 28 {
                0..=5 => {
                    output.extend(format!("entry {} of {};\n", value % 300, value % 7).bytes())
                }
                6..=9 => output.extend((value / 7 % 50_000).to_le_bytes()),
                10 | 11 => output.extend_from_within(output.len() * 2 / 3..),
                12 => output.resize(output.len() + value as usize % 900, value as u8),
                _ => output.extend(value.to_le_bytes()),
            }
        }
        output.truncate(len);
        output
    }

    /// A plan with parameters from the whole range of the format.
    fn plan(size: Size, seed: usize) -> Plan {
        let all: Vec<u8> = (0..64)
            .filter(|&number| context(number).is_some())
            .collect();
        let pick = |count: usize, step: usize| -> Vec<u8> {
            (0..count)
                .map(|i| all[(seed + i * step) % all.len()])
                .collect()
        };
        let mut runs = pick(size.runs(), 5);
        runs[0] = 1 + seed as u8 % 8;
        let codes = 2 * (size.contexts() + size.runs());
        Plan {
            contexts: pick(size.contexts(), 3),
            runs,
            direct: pick(4, 11),
            item: 1 + seed % 9,
            row: seed * 7 % 90,
            codes: (0..codes).map(|i| (i * 37 + seed * 101) as u8).collect(),
        }
    }

    #[test]
    fn every_implementation_codes_alike() {
        let mut portable = portable::Memory::default();
        let mut memory = Memory::default();
        for seed in 0..12 {
            for size in [Size::Small, Size::Large] {
                let plan = plan(size, seed);
                let data = data(70_000 + seed * 9_000, seed as u32);
                let stored = [seed % 4 == 1, seed % 4 == 2];
                let (mut expected, mut output) = (Vec::new(), Vec::new());
                let slow = &mut portable;
                sized!(
                    size,
                    portable::encode(&plan, slow, &stored, &data, &mut expected)
                );
                encode(&plan, &mut memory, &stored, &data, &mut output);
                assert!(output == expected, "{size:?} model with plan {seed}");

                let mut restored = vec![0; data.len()];
                decode(&plan, &mut memory, &expected, &mut restored).unwrap();
                assert!(restored == data);
                restored.fill(0);
                sized!(size, portable::decode(&plan, slow, &output, &mut restored)).unwrap();
                assert!(restored == data);
            }
        }
    }
}
