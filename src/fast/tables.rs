//! Constant tables of the fast model.

use super::model::{RUN_STATES, STATES};

/// Counts a state stands for: symbols seen, then other symbols seen.
const COUNTS: [(u8, u8); STATES] = {
    let mut counts = [(0, 0); STATES];
    let mut state = 1;
    let mut others = 0;
    while others < 4 {
        let mut seen = 1;
        while seen <= CAPS[others] {
            counts[state] = (seen, others as u8);
            state += 1;
            seen += 1;
        }
        others += 1;
    }
    counts
};
/// Largest number seen for each number of others.
const CAPS: [u8; 4] = [14, 8, 5, 4];

const fn state_of(seen: u8, others: u8) -> u8 {
    let others = if others > 3 { 3 } else { others };
    let cap = CAPS[others as usize];
    let seen = if seen > cap { cap } else { seen };
    let mut state = 0;
    while state < STATES {
        if COUNTS[state].0 == seen && COUNTS[state].1 == others {
            return state as u8;
        }
        state += 1;
    }
    0
}

/// Forget half of what exceeds two.
const fn discount(count: u8) -> u8 {
    if count > 2 {
        2 + (count - 2) / 2
    } else {
        count
    }
}

/// State of a symbol after it occurred.
pub(super) const HIT: [u8; STATES] = {
    let mut next = [1; STATES];
    let mut state = 1;
    while state < STATES {
        let (seen, others) = COUNTS[state];
        next[state] = state_of(seen + 1, discount(others));
        state += 1;
    }
    next
};

/// State of a symbol after another one occurred.
pub(super) const MISS: [u8; STATES] = {
    let mut next = [0; STATES];
    let mut state = 1;
    while state < STATES {
        let (seen, others) = COUNTS[state];
        next[state] = state_of(discount(seen), others + 1);
        state += 1;
    }
    next
};

/// State of a run after another byte, and after the same byte. The low five
/// bits count the repetitions, and 32 marks a context that has changed.
pub(super) const RUN_STEP: [[u8; RUN_STATES]; 2] = {
    let mut next = [[33; RUN_STATES]; 2];
    next[0][0] = 1;
    next[1][0] = 1;
    let mut state = 1;
    while state < RUN_STATES {
        let count = state as u8 & 31;
        next[1][state] = state as u8 & 32 | if count < 31 { count + 1 } else { 31 };
        state += 1;
    }
    next[0][32] = 1;
    next[1][32] = 1;
    next
};

/// Weight class by the length of the match.
pub(super) const MATCH_CLASS: [u8; 65] = {
    let mut class = [7; 65];
    let mut length = 0;
    while length < 64 {
        class[length] = match length {
            0 => 0,
            1..=7 => 1,
            8..=11 => 2,
            12..=15 => 3,
            16..=23 => 4,
            24..=31 => 5,
            _ => 6,
        };
        length += 1;
    }
    class
};

/// Evidence for the predicted byte by the length of the match, in 1/16 bit.
pub(super) const MATCH_EVIDENCE: [i8; 65] = {
    let mut evidence = [106; 65];
    let begin = [
        0, 23, 35, 46, 58, 23, 30, 37, 44, 48, 53, 58, 62, 65, 67, 69,
    ];
    let mut length = 0;
    while length < 64 {
        evidence[length] = match length {
            0..=15 => begin[length],
            16..=23 => 76,
            24..=31 => 83,
            32..=39 => 90,
            _ => 97,
        };
        length += 1;
    }
    evidence
};
