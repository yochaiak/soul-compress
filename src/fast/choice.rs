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

/// Every profile is tried on so many pieces of this size, and so many of the
/// best ones on more. The pieces of a small frame are smaller.
const FIRST: [usize; 2] = [2, 4096];
const FINALISTS: usize = 4;
const SECOND: [usize; 2] = [8, 8192];
const SMALL_FRAME: usize = 1 << 20;
/// Bytes that are searched for the lengths of records: the statistics look at
/// so many bytes and at first only at one part in `SPARSE` of them.
const RECORD_BYTES: usize = 40_960;
const STATISTICS_BYTES: usize = 16_384;
const SPARSE: usize = 2;
/// Other lengths are tried on so many bytes, or on four rows.
const LENGTH_BYTES: usize = 16_384;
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
    let places = |[pieces, bytes]: [usize; 2]| -> Vec<usize> {
        let modelled: Vec<usize> = (0..frame.len())
            .step_by(bytes)
            .filter(|place| !stored[place / CHUNK_BYTES])
            .collect();
        let count = modelled.len().min(pieces);
        (0..count)
            .map(|piece| modelled[piece * modelled.len() / count])
            .collect()
    };
    let [count, mut bytes] = SECOND;
    if frame.len() < SMALL_FRAME {
        bytes /= 2;
    }
    let (first, second) = (places(FIRST), places([count, bytes]));
    let middle = *second.get(second.len() / 2)?;
    let mut output = Vec::new();
    let mut trial = |plan: &Plan, sample: &[u8]| {
        output.clear();
        machine::encode(plan, memory, &[], sample, &mut output);
        output.len()
    };

    // Records need bytes that follow each other.
    let begin = middle.min(frame.len().saturating_sub(RECORD_BYTES));
    let records = &frame[begin..frame.len().min(begin + RECORD_BYTES)];
    let (items, rows) = lags(records, STATISTICS_BYTES, SPARSE);
    let item = items.first().copied().unwrap_or(1);
    let row = rows.first().copied().unwrap_or(0);

    let (sample, _) = pieces(frame, &first, FIRST[1], Transform::None);
    let mut ranked: Vec<(usize, Plan)> = profiles::of(size)
        .iter()
        .map(|profile| {
            let plan = profile.plan(item, row);
            (trial(&plan, &sample), plan)
        })
        .collect();
    ranked.sort_by_key(|(size, _)| *size);
    ranked.truncate(FINALISTS);
    let (sample, _) = pieces(frame, &second, bytes, Transform::None);
    for (size, plan) in &mut ranked {
        *size = trial(plan, &sample);
    }
    let (_, mut plan) = ranked.into_iter().min_by_key(|(size, _)| *size)?;

    let [by_item, by_row] = plan.needs_lengths();
    let mut others = Vec::new();
    if by_item {
        others.push((1, row));
    }
    if by_row {
        others.extend(rows.get(1).map(|&row| (item, row)));
    }
    others.retain(|&other| other != (item, row));
    if !others.is_empty() {
        let sample = &records[..records.len().min(LENGTH_BYTES.max(4 * row))];
        let mut least = trial(&plan, sample);
        for (item, row) in others {
            let other = Plan {
                item,
                row,
                ..plan.clone()
            };
            let size = trial(&other, sample);
            if size < least {
                (least, plan) = (size, other);
            }
        }
    }

    let mut transform = Transform::None;
    let mut least = None;
    for other in [Transform::X86, Transform::Arm64] {
        let (changed, branches) = pieces(frame, &second, bytes, other);
        if branches * 1024 >= BRANCHES * changed.len() {
            let before = *least.get_or_insert_with(|| trial(&plan, &sample));
            let size = trial(&plan, &changed);
            if size < before {
                (least, transform) = (Some(size), other);
            }
        }
    }
    Some(Choice {
        plan,
        transform,
        stored,
    })
}

/// Pieces of a frame after a transform, and how many branches it changed.
fn pieces(frame: &[u8], places: &[usize], bytes: usize, transform: Transform) -> (Vec<u8>, usize) {
    let mut sample = Vec::with_capacity(places.len() * bytes);
    let mut branches = 0;
    for &place in places {
        let begin = sample.len();
        sample.extend(&frame[place..frame.len().min(place + bytes)]);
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
