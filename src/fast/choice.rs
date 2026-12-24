//! Encoder-side choice of each frame's plan by trials on a sample.
//!
//! The decoder reads the choice from the frame head, so this analysis is not
//! part of the format. It uses integers only, which keeps archives identical
//! on every platform.

use super::{
    branches::Transform,
    machine::{self, Memory, Size},
    model::CHUNK_BYTES,
    plan::Plan,
    profiles,
};
use crate::records::lags;

/// A sample consists of so many pieces of this size.
const PIECES: usize = 8;
const PIECE_BYTES: usize = 32_768;
/// Every profile sees this many bytes, and the best ones see the whole sample.
const FIRST_BYTES: usize = 65_536;
const FINALISTS: usize = 3;
/// Bytes that are searched for the lengths of records.
const RECORD_BYTES: usize = 73_728;
/// Branches in 1024 bytes from which on a transform is tried.
const BRANCHES: usize = 3;

/// How to code a frame.
pub(super) struct Choice {
    pub plan: Plan,
    pub transform: Transform,
    /// Chunks that the model skips.
    pub stored: Vec<bool>,
}

/// The best way found to code `frame`, or none if all of it should be stored.
pub(super) fn choose(frame: &[u8], size: Size, memory: &mut Memory) -> Option<Choice> {
    let stored: Vec<bool> = frame.chunks(CHUNK_BYTES).map(is_noise).collect();
    let modelled: Vec<usize> = (0..frame.len())
        .step_by(PIECE_BYTES)
        .filter(|place| !stored[place / CHUNK_BYTES])
        .collect();
    let count = modelled.len().min(PIECES);
    let places: Vec<usize> = (0..count)
        .map(|piece| modelled[piece * modelled.len() / count])
        .collect();
    let middle = *places.get(count / 2)?;
    let (sample, _) = pieces(frame, &places, Transform::None);
    let mut output = Vec::new();
    let mut trial = |plan: &Plan, sample: &[u8]| {
        output.clear();
        machine::encode(plan, memory, &[], sample, &mut output);
        output.len()
    };

    let begin = middle.min(frame.len().saturating_sub(RECORD_BYTES));
    let (items, rows) = lags(&frame[begin..frame.len().min(begin + RECORD_BYTES)]);
    let item = items.first().copied().unwrap_or(1);
    let row = rows.first().copied().unwrap_or(0);
    let mut ranked: Vec<_> = profiles::of(size)
        .iter()
        .map(|profile| {
            let plan = profile.plan(item, row);
            let bytes = trial(&plan, &sample[..sample.len().min(FIRST_BYTES)]);
            (bytes, plan)
        })
        .collect();
    ranked.sort_by_key(|(bytes, _)| *bytes);
    ranked.truncate(FINALISTS);
    for (bytes, plan) in &mut ranked {
        *bytes = trial(plan, &sample);
    }
    let (mut bytes, mut plan) = ranked.into_iter().min_by_key(|(bytes, _)| *bytes)?;

    let [by_item, by_row] = plan.needs_lengths();
    let mut others = Vec::new();
    if by_item {
        others.extend(items.get(1).map(|&item| (item, row)));
        others.push((1, row));
    }
    if by_row {
        others.extend(rows.iter().skip(1).take(2).map(|&row| (item, row)));
    }
    for (item, row) in others {
        let other = Plan {
            item,
            row,
            ..plan.clone()
        };
        let size = trial(&other, &sample);
        if size < bytes {
            (bytes, plan) = (size, other);
        }
    }

    let mut transform = Transform::None;
    for other in [Transform::X86, Transform::Arm64] {
        let (sample, branches) = pieces(frame, &places, other);
        if branches * 1024 >= BRANCHES * sample.len() {
            let size = trial(&plan, &sample);
            if size < bytes {
                (bytes, transform) = (size, other);
            }
        }
    }
    Some(Choice {
        plan,
        transform,
        stored,
    })
}

/// The pieces at `places` after a transform, and how many branches it changed.
fn pieces(frame: &[u8], places: &[usize], transform: Transform) -> (Vec<u8>, usize) {
    let mut sample = Vec::with_capacity(PIECES * PIECE_BYTES);
    let mut branches = 0;
    for &place in places {
        let begin = sample.len();
        sample.extend(&frame[place..frame.len().min(place + PIECE_BYTES)]);
        branches += transform.apply(&mut sample[begin..], place);
    }
    (sample, branches)
}

/// Whether the bytes of `chunk` are nearly as mixed as random ones, as in
/// compressed or encrypted data. The model would gain next to nothing.
fn is_noise(chunk: &[u8]) -> bool {
    let mut counts = [0u64; 256];
    for &byte in chunk {
        counts[usize::from(byte)] += 1;
    }
    // Pairs of equal bytes are at most a tenth more frequent than one in 256.
    let equal: u64 = counts.iter().map(|count| count * count).sum();
    let len = chunk.len() as u64;
    equal * 256 * 10 < len * len * 11
}

#[cfg(test)]
mod tests {
    use super::{choose, is_noise, Memory, Size, Transform};

    /// Bytes without any structure.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 1u64;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 32) as u8
            })
            .collect()
    }

    #[test]
    fn only_mixed_bytes_are_noise() {
        assert!(is_noise(&noise(65_536)));
        let half: Vec<u8> = noise(65_536).iter().map(|byte| byte / 2).collect();
        assert!(!is_noise(&half));
        assert!(!is_noise(b"noise"));
        assert!(!is_noise(&[]));
    }

    #[test]
    fn a_frame_of_noise_is_stored() {
        let mut memory = Memory::default();
        assert!(choose(&[], Size::Small, &mut memory).is_none());
        assert!(choose(&noise(100_000), Size::Small, &mut memory).is_none());
        let mixed = [noise(65_536), vec![7; 65_536], noise(65_536)].concat();
        let choice = choose(&mixed, Size::Small, &mut memory).unwrap();
        assert_eq!(choice.stored, [true, false, true]);
        assert_eq!(choice.transform, Transform::None);
    }
}
