//! The model choices of one frame, as its head stores them.

use super::{
    coder::{read_varint, write_varint},
    contexts::{context, needs_lengths, Context, History, Lengths},
    machine::Size,
    model::{DIRECT, RUN_STATES, STATES},
    tables::{CURVES, RUN_CURVES, SCALES},
};
use crate::invalid;
use std::io::{self, Read};

pub(super) const MAX_ROW: usize = 65_535;

/// Contexts of every kind, the record structure and the evidence curves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    /// Contexts that keep a state for every half byte.
    pub contexts: Vec<u8>,
    /// Contexts that keep the last byte. The first one consists of the last one
    /// to eight bytes, by its number, and also finds matches.
    pub runs: Vec<u8>,
    /// Contexts whose evidence is learned directly.
    pub direct: Vec<u8>,
    /// Length of an item in a record, at least one.
    pub item: usize,
    /// Length of a record or an image line, or zero.
    pub row: usize,
    /// Evidence curves of all contexts and then all runs, first for the upper
    /// and then for the lower half bytes.
    pub codes: Vec<u8>,
}

impl Plan {
    /// Append the fields of a frame head.
    pub(super) fn write(&self, output: &mut Vec<u8>) {
        output.push(self.item as u8);
        write_varint(output, self.row);
        for numbers in [&self.contexts, &self.runs, &self.direct, &self.codes] {
            output.extend(numbers);
        }
    }

    /// Read what [`Plan::write`] has written for a model of this size.
    pub(super) fn read(size: Size, input: &mut impl Read) -> io::Result<Self> {
        let (contexts, runs) = (size.contexts(), size.runs());
        let mut plan = Plan {
            contexts: vec![0; contexts],
            runs: vec![0; runs],
            direct: vec![0; DIRECT],
            codes: vec![0; 2 * (contexts + runs)],
            ..Plan::default()
        };
        let mut item = [0];
        input.read_exact(&mut item)?;
        plan.item = usize::from(item[0]);
        plan.row = read_varint(input)?;
        input.read_exact(&mut plan.contexts)?;
        input.read_exact(&mut plan.runs)?;
        input.read_exact(&mut plan.direct)?;
        input.read_exact(&mut plan.codes)?;
        let known = |numbers: &[u8]| numbers.iter().all(|&number| context(number).is_some());
        if plan.item == 0
            || plan.row > MAX_ROW
            || !(1..=8).contains(&plan.runs[0])
            || ![&plan.contexts, &plan.runs, &plan.direct]
                .into_iter()
                .all(|x| known(x))
        {
            return Err(invalid("unknown context or invalid record structure"));
        }
        Ok(plan)
    }

    /// Evidence in 1/16 bit for half byte `half`, a context and every state.
    pub(super) fn evidence(&self, half: usize, context: usize) -> [i8; STATES] {
        let place = half * (self.contexts.len() + self.runs.len()) + context;
        scaled(&CURVES, self.codes[place])
    }

    /// The same for a run.
    pub(super) fn run_evidence(&self, half: usize, run: usize) -> [i8; RUN_STATES] {
        let place = half * (self.contexts.len() + self.runs.len()) + self.contexts.len() + run;
        scaled(&RUN_CURVES, self.codes[place])
    }

    /// Whether any context depends on the length of items or of rows.
    pub(super) fn needs_lengths(&self) -> [bool; 2] {
        let mut needs = [false; 2];
        for source in self.sources() {
            let [item, row] = needs_lengths(source);
            needs = [needs[0] || item, needs[1] || row];
        }
        needs
    }

    pub(super) fn contexts<const N: usize>(&self, numbers: &[u8]) -> [Context; N] {
        std::array::from_fn(|i| context(numbers[i]).unwrap_or_default())
    }

    /// The summaries that the contexts are made of.
    fn sources(&self) -> impl Iterator<Item = u8> + '_ {
        let numbers = [&self.contexts, &self.runs, &self.direct];
        let contexts = numbers.into_iter().flatten().copied().map(context);
        contexts.map(|context| context.unwrap_or_default().source)
    }

    pub(super) fn history(&self) -> History {
        let lengths = Lengths {
            item: self.item,
            row: self.row,
        };
        History::new(self.sources(), lengths)
    }
}

/// The curve that the low half of `code` names, times the scale of the high half.
fn scaled<const LEN: usize>(curves: &[[i8; LEN]; 16], code: u8) -> [i8; LEN] {
    let scale = SCALES[usize::from(code >> 4)];
    curves[usize::from(code & 15)].map(|value| {
        let value = (i32::from(value) * scale + 32) >> 6;
        value.clamp(-112, 112) as i8
    })
}
