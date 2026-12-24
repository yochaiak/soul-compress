//! Plans that suit common kinds of data, found on development files.
//!
//! The encoder tries them on a sample of each frame. They are not part of the
//! format, because every frame head contains its whole plan.

use super::{machine::Size, model::DIRECT, plan::Plan};

/// A plan without the lengths of records.
pub(super) struct Profile {
    contexts: &'static [u8],
    runs: &'static [u8],
    direct: [u8; DIRECT],
    codes: &'static [u8],
}

impl Profile {
    pub(super) fn plan(&self, item: usize, row: usize) -> Plan {
        Plan {
            contexts: self.contexts.to_vec(),
            runs: self.runs.to_vec(),
            direct: self.direct.to_vec(),
            item,
            row,
            codes: self.codes.to_vec(),
        }
    }
}

pub(super) fn of(size: Size) -> &'static [Profile] {
    match size {
        Size::Small => &SMALL,
        Size::Large => &LARGE,
    }
}

#[rustfmt::skip]
const SMALL: [Profile; 8] = [
    Profile {
        contexts: &[12, 26, 27, 31, 41, 42, 43, 49],
        runs: &[6, 3, 8],
        direct: [0, 42, 5, 41],
        codes: &[167, 155, 152, 153, 167, 155, 153, 155, 153, 157, 157, 153, 152, 153, 153, 153, 152, 139, 155, 155, 155, 152],
    },
    Profile {
        contexts: &[3, 9, 10, 27, 28, 29, 51, 61],
        runs: &[6, 4, 23],
        direct: [0, 5, 61, 3],
        codes: &[150, 154, 154, 150, 134, 154, 150, 150, 145, 148, 151, 150, 157, 167, 149, 149, 152, 150, 150, 145, 164, 150],
    },
    Profile {
        contexts: &[11, 15, 17, 19, 30, 46, 51, 60],
        runs: &[6, 27, 32],
        direct: [0, 1, 11, 20],
        codes: &[142, 158, 157, 167, 156, 167, 157, 164, 146, 150, 150, 156, 147, 158, 156, 148, 155, 158, 164, 146, 158, 156],
    },
    Profile {
        contexts: &[17, 20, 40, 42, 48, 49, 53, 55],
        runs: &[6, 18, 44],
        direct: [0, 18, 49, 48],
        codes: &[146, 152, 146, 154, 150, 146, 146, 164, 176, 150, 147, 130, 146, 146, 146, 146, 130, 146, 146, 151, 147, 147],
    },
    Profile {
        contexts: &[3, 9, 26, 27, 29, 51, 55, 57],
        runs: &[6, 4, 56],
        direct: [0, 27, 57, 3],
        codes: &[154, 157, 154, 154, 154, 154, 168, 157, 146, 149, 149, 157, 157, 158, 152, 152, 154, 157, 155, 146, 170, 146],
    },
    Profile {
        contexts: &[8, 19, 30, 40, 42, 43, 46, 48],
        runs: &[6, 42, 46],
        direct: [0, 46, 42, 30],
        codes: &[155, 155, 155, 155, 152, 155, 152, 153, 152, 147, 147, 155, 155, 155, 148, 167, 148, 152, 153, 152, 152, 147],
    },
    Profile {
        contexts: &[16, 18, 24, 26, 27, 42, 58, 60],
        runs: &[6, 3, 32],
        direct: [0, 1, 14, 28],
        codes: &[157, 157, 155, 156, 158, 148, 159, 156, 176, 158, 152, 145, 147, 155, 156, 147, 147, 112, 164, 176, 159, 172],
    },
    Profile {
        contexts: &[2, 3, 9, 10, 27, 29, 57, 58],
        runs: &[6, 4, 9],
        direct: [0, 1, 61, 3],
        codes: &[154, 154, 154, 154, 154, 154, 152, 154, 146, 149, 170, 154, 154, 157, 153, 155, 153, 153, 167, 146, 149, 170],
    },
];

#[rustfmt::skip]
const LARGE: [Profile; 0] = [
];
