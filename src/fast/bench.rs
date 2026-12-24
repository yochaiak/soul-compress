//! Development harness: one frame in a chosen shape, without a file format.

use super::model;
pub use super::model::Plan;

macro_rules! harness {
    ($name:ident, $(($n:literal, $r:literal, $w:literal, $slots:literal, $runs:literal, $rows:literal)),* $(,)?) => {
        pub mod $name {
            use super::{model::$name as inner, Plan};
            pub use inner::Memory;

            /// `logs` are the sizes of slots, runs, rows and joined runs.
            #[allow(unsafe_code, unused_unsafe)]
            pub fn encode(plan: &Plan, memory: &mut Memory, logs: [u32; 4], data: &[u8], output: &mut Vec<u8>) {
                match (plan.contexts.len(), plan.runs.len(), logs) {
                    // SAFETY: the module only exists where NEON is part of the baseline.
                    $(($n, $r, [$slots, $runs, $rows, joins]) => unsafe {
                        inner::encode::<$n, $r, $w, { 1 << $slots }, { 1 << $runs }, { 1 << $rows }>(plan, memory, 1 << joins, data, output)
                    },)*
                    other => panic!("no shape {other:?}"),
                }
            }

            #[allow(unsafe_code, unused_unsafe)]
            pub fn decode(plan: &Plan, memory: &mut Memory, logs: [u32; 4], input: &[u8], data: &mut [u8]) -> Option<()> {
                match (plan.contexts.len(), plan.runs.len(), logs) {
                    // SAFETY: the module only exists where NEON is part of the baseline.
                    $(($n, $r, [$slots, $runs, $rows, joins]) => unsafe {
                        inner::decode::<$n, $r, $w, { 1 << $slots }, { 1 << $runs }, { 1 << $rows }>(plan, memory, 1 << joins, input, data)
                    },)*
                    other => panic!("no shape {other:?}"),
                }
            }
        }
    };
}

macro_rules! shapes {
    ($name:ident) => {
        harness!(
            $name,
            (4, 3, 1, 15, 15, 13),
            (8, 3, 2, 15, 16, 13),
            (8, 7, 2, 15, 15, 13),
            (16, 7, 3, 16, 15, 13),
        );
    };
}

shapes!(portable);
#[cfg(all(
    target_arch = "aarch64",
    target_feature = "neon",
    target_feature = "rdm"
))]
shapes!(neon);
