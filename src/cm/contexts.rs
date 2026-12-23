//! What the model remembers of the decoded bytes, and the contexts it derives.

use super::model::{Shape, CONTEXTS};
use super::tables::hash;

/// The context functions. A context's number also salts its hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Context {
    /// The last one, two, three, four, six or eight bytes.
    Order1 = 1,
    Order2,
    Order3,
    Order4,
    Order6,
    Order8,
    /// The current word, alone or with one of the two words before it.
    Word,
    WordAndPrevious,
    WordAndEarlier,
    /// Bytes that most recently followed the last one or two bytes.
    AfterByte,
    AfterPair,
    LongAfterPair,
    /// The byte expected by the long match.
    Match,
    /// Character classes of the last eight bytes.
    Classes,
    /// Column in the line, with the byte above.
    Column,
    /// The last four punctuation bytes, with the current word.
    Punctuation,
    /// The current delimited field so far, and its counterpart one line up.
    Field,
    FieldAbove,
    /// Sparse selections of the last bytes.
    HighNibbles,
    Bytes2And4,
    Bytes3And4,
    Byte2,
    /// Position modulo sixteen, with the last byte.
    Alignment,
    /// The beginning of the line, with the last byte.
    LineStart,
    Bytes12And56,
    Bytes2And3,
    /// Position within the record item, with the last two bytes.
    Phase,
    Byte3,
    /// Planar extrapolation from the left and upper neighbours.
    Gradient,
    /// The byte one row up, with the column, its successor or the byte above it.
    UpAndColumn,
    UpAndNext,
    UpTwice,
    /// The column in the row, with the last byte.
    RowColumn,
}

/// The contexts of the text, binary and record sets.
pub(super) const SETS: [[Context; CONTEXTS]; 3] = {
    use Context::*;
    [
        [
            Order1,
            Order3,
            Order4,
            Order6,
            Order8,
            Word,
            WordAndPrevious,
            WordAndEarlier,
            AfterByte,
            AfterPair,
            Match,
            Classes,
            Column,
            Punctuation,
            Field,
            FieldAbove,
        ],
        [
            Order1,
            Order2,
            Order3,
            Order4,
            Order8,
            AfterByte,
            Match,
            HighNibbles,
            Bytes2And4,
            Bytes3And4,
            Byte2,
            Classes,
            LongAfterPair,
            Alignment,
            LineStart,
            Bytes12And56,
        ],
        [
            Order1,
            Order2,
            Order3,
            Order6,
            Order8,
            AfterByte,
            Match,
            HighNibbles,
            Bytes2And3,
            Phase,
            Byte3,
            Gradient,
            UpAndColumn,
            UpAndNext,
            UpTwice,
            RowColumn,
        ],
    ]
};

const FIELDS: usize = 64;

/// The decoded bytes in a ring, with running summaries of the text structure.
pub(super) struct Trace {
    history: Vec<u8>,
    position: u64,
    /// The last eight bytes, newest in the low byte.
    recent: u64,
    /// Three bits for the class of each recent byte, newest lowest.
    classes: u32,
    after_byte: [u32; 256],
    after_pair: Vec<u32>,

    /// Hashes of the current word, or zero, and of the two words before it.
    words: [u32; 3],
    punctuation: u32,

    /// Positions where the current and the previous line begin.
    line: u64,
    previous_line: u64,
    line_start: u16,

    field: usize,
    field_hash: u32,
    field_begin: u64,
    /// One more than the position of each field in this and the previous line, or zero.
    fields: [u64; FIELDS],
    fields_above: [u64; FIELDS],
}

impl Trace {
    pub(super) fn new(window: usize) -> Self {
        let mut fields = [0; FIELDS];
        fields[0] = 1;
        Trace {
            history: vec![0; window],
            position: 0,
            recent: 0,
            classes: 0,
            after_byte: [0; 256],
            after_pair: vec![0; 65_536],
            words: [0; 3],
            punctuation: 0,
            line: 0,
            previous_line: 0,
            line_start: 0,
            field: 0,
            field_hash: 0,
            field_begin: 0,
            fields,
            fields_above: [0; FIELDS],
        }
    }

    pub(super) fn position(&self) -> u64 {
        self.position
    }

    pub(super) fn window(&self) -> u64 {
        self.history.len() as u64
    }

    pub(super) fn recent(&self) -> u64 {
        self.recent
    }

    /// Classes of the last four bytes.
    pub(super) fn recent_classes(&self) -> usize {
        self.classes as usize & 0xfff
    }

    /// The byte at an absolute position; an older one has been replaced by a newer.
    #[inline(always)]
    pub(super) fn at(&self, position: u64) -> u8 {
        self.history[position as usize & (self.history.len() - 1)]
    }

    /// The byte a distance back, or zero for no distance and before the beginning.
    #[inline(always)]
    fn back(&self, distance: usize) -> u64 {
        let distance = distance as u64;
        if distance == 0 || distance > self.position {
            return 0;
        }
        u64::from(self.at(self.position - distance))
    }

    pub(super) fn append(&mut self, byte: u8) {
        let value = u32::from(byte);
        let after_byte = &mut self.after_byte[self.recent as usize & 0xff];
        *after_byte = *after_byte << 8 | value;
        let after_pair = &mut self.after_pair[self.recent as usize & 0xffff];
        *after_pair = *after_pair << 8 | value;

        let mask = self.history.len() - 1;
        self.history[self.position as usize & mask] = byte;
        self.position += 1;
        self.recent = self.recent << 8 | u64::from(byte);
        self.classes = self.classes << 3 | class(byte);

        if byte.is_ascii_alphabetic() || byte >= 128 {
            self.words[0] = extend(self.words[0], byte.to_ascii_lowercase());
        } else if self.words[0] != 0 {
            self.words = [0, self.words[0], self.words[1]];
        }
        if !byte.is_ascii_alphanumeric() && byte < 128 {
            self.punctuation = self.punctuation << 8 | value;
        }

        if byte == b'\n' {
            self.previous_line = self.line;
            self.line = self.position;
            self.line_start = 0;
            self.fields_above = std::mem::replace(&mut self.fields, [0; FIELDS]);
            self.begin_field(0);
        } else {
            if self.position - self.line <= 4 {
                self.line_start = self.line_start << 8 | u16::from(byte);
            }
            if matches!(byte, b',' | b';' | b'\t' | b'|') {
                self.begin_field(self.field + 1);
            } else {
                self.field_hash = extend(self.field_hash, byte);
            }
        }
    }

    fn begin_field(&mut self, field: usize) {
        self.field = field;
        self.field_hash = 0;
        self.field_begin = self.position;
        if let Some(begin) = self.fields.get_mut(field) {
            *begin = self.position + 1;
        }
    }

    /// Bytes of the same field one line up: the one aligned with the next byte, and its successor.
    fn field_above(&self) -> u64 {
        let begin = self.fields_above[self.field.min(FIELDS - 1)];
        if begin == 0 {
            return 0;
        }
        let aligned = begin - 1 + (self.position - self.field_begin);
        let byte = |position| {
            if position < self.line {
                u64::from(self.at(position))
            } else {
                0
            }
        };
        byte(aligned) | byte(aligned + 1) << 8
    }

    /// Hash of every context in a set. `matched` is the long match's byte and length.
    pub(super) fn hashes(
        &self,
        set: &[Context; CONTEXTS],
        shape: Shape,
        matched: (u8, usize),
    ) -> [u32; CONTEXTS] {
        set.map(|context| {
            let value = self.value(context, shape, matched);
            hash(value, context as u64)
        })
    }

    fn value(&self, context: Context, shape: Shape, matched: (u8, usize)) -> u64 {
        let recent = self.recent;
        let last = recent & 0xff;
        let [word, previous, earlier] = self.words.map(u64::from);
        let Shape { item, row, .. } = shape;
        let phase = self.position % item as u64;
        let column = || match row {
            0 => 0,
            _ => self.position % row as u64,
        };
        match context {
            Context::Order1 => last,
            Context::Order2 => recent & 0xffff,
            Context::Order3 => recent & 0xff_ffff,
            Context::Order4 => recent & 0xffff_ffff,
            Context::Order6 => recent & 0xffff_ffff_ffff,
            Context::Order8 => recent,
            Context::Word if word == 0 => recent & 0xffff | 1 << 40,
            Context::Word => word,
            Context::WordAndPrevious => word << 32 | previous,
            Context::WordAndEarlier => word << 32 | earlier,
            Context::AfterByte => u64::from(self.after_byte[last as usize]) & 0xff_ffff,
            Context::AfterPair => {
                let after = self.after_pair[recent as usize & 0xffff];
                (u64::from(after) & 0xffff) << 16 | last
            }
            Context::LongAfterPair => {
                u64::from(self.after_pair[recent as usize & 0xffff]) & 0xff_ffff
            }
            Context::Match => {
                let (byte, length) = matched;
                last | u64::from(byte) << 8 | (length.min(15) as u64) << 24
            }
            Context::Classes => u64::from(self.classes) & 0xff_ffff,
            Context::Column => {
                let column = self.position - self.line;
                let above = self.previous_line + column;
                let above = if above < self.line { self.at(above) } else { 0 };
                column.min(255) | u64::from(above) << 8
            }
            Context::Punctuation => u64::from(self.punctuation) | word << 32,
            Context::Field => u64::from(self.field_hash) | (self.field as u64) << 32,
            Context::FieldAbove => self.field_above() | last << 16,
            Context::HighNibbles => recent & 0xf0f0_f0f0,
            Context::Bytes2And4 => recent & 0xff00_ff00,
            Context::Bytes3And4 => recent >> 16 & 0xffff,
            Context::Byte2 => recent >> 8 & 0xff,
            Context::Alignment => self.position & 15 | last << 8,
            Context::LineStart => u64::from(self.line_start) | last << 16,
            Context::Bytes12And56 => recent & 0xffff_0000_ffff,
            Context::Bytes2And3 => recent & 0x00ff_ff00,
            Context::Phase => phase | (recent & 0xffff) << 8,
            Context::Byte3 => recent >> 16 & 0xff,
            Context::Gradient => {
                let (up, left) = (self.back(row), self.back(item));
                let up_left = if row > 0 { self.back(row + item) } else { 0 };
                let planar = (up + left).wrapping_sub(up_left) & 0xff;
                planar | (left.wrapping_sub(up_left) & 0xf8) << 8 | phase << 16
            }
            Context::UpAndColumn => self.back(row) | column() << 8,
            Context::UpAndNext => {
                self.back(row) | self.back(row.saturating_sub(1)) << 8 | last << 16
            }
            Context::UpTwice => self.back(row) | self.back(2 * row) << 8 | phase << 16,
            Context::RowColumn => column() | last << 16,
        }
    }
}

fn class(byte: u8) -> u32 {
    match byte {
        b'a'..=b'z' => 1,
        b'A'..=b'Z' => 2,
        b'0'..=b'9' => 3,
        b' ' | b'\t' => 4,
        b'\n' | b'\r' => 5,
        0..=31 => 6,
        128..=255 => 7,
        _ => 0,
    }
}

/// Hash of a word or field extended by one byte.
fn extend(hash: u32, byte: u8) -> u32 {
    hash.wrapping_add(u32::from(byte) + 1)
        .wrapping_mul(0x2f0b_4c47)
        .rotate_left(11)
}

#[cfg(test)]
mod tests {
    use super::{Context, Trace, SETS};
    use crate::cm::model::{Mode, Shape};

    fn after(text: &[u8]) -> Trace {
        let mut trace = Trace::new(1 << 14);
        for &byte in text {
            trace.append(byte);
        }
        trace
    }

    fn value(text: &[u8], context: Context) -> u64 {
        after(text).value(context, Shape::default(), (0, 0))
    }

    #[test]
    fn sets_hold_distinct_contexts() {
        for set in SETS {
            for (index, context) in set.iter().enumerate() {
                assert!(!set[..index].contains(context), "{context:?}");
            }
        }
    }

    #[test]
    fn fields_align_with_the_line_above() {
        let above = |text: &[u8]| value(text, Context::FieldAbove) & 0xffff;
        let pair = |a: u8, b: u8| u64::from(a) | u64::from(b) << 8;
        assert_eq!(above(b"alpha,beta\n"), pair(b'a', b'l'));
        assert_eq!(above(b"alpha,beta\nxy,b"), pair(b'e', b't'));
        assert_eq!(above(b"alpha,beta\nxy,bet"), pair(b'a', b'\n'));
        assert_eq!(above(b"alpha,beta\nxy,beta"), pair(b'\n', 0));
        assert_eq!(above(b"alpha,beta\nxy,beta1"), 0);
        assert_eq!(above(b"alpha,beta\nxy,beta,"), 0);
    }

    #[test]
    fn words_ignore_case_and_columns_see_the_byte_above() {
        assert_eq!(
            value(b"The", Context::Word),
            value(b"so THE", Context::Word)
        );
        assert_ne!(
            value(b"a the", Context::WordAndPrevious),
            value(b"b the", Context::WordAndPrevious)
        );
        assert_eq!(value(b"abc\nxy", Context::Column), 2 | u64::from(b'c') << 8);
        assert_eq!(value(b"abc\nwxyz", Context::Column), 4);
    }

    #[test]
    fn record_neighbours_come_from_the_transmitted_structure() {
        let trace = after(&(0..40).collect::<Vec<u8>>());
        let shape = Shape {
            mode: Mode::Record,
            item: 2,
            row: 10,
            ..Shape::default()
        };
        assert_eq!(trace.value(Context::UpAndColumn, shape, (0, 0)), 30);
        assert_eq!(trace.value(Context::UpTwice, shape, (0, 0)), 30 | 20 << 8);
        // Left 38, up 30 and up-left 28 extrapolate to 40.
        assert_eq!(trace.value(Context::Gradient, shape, (0, 0)), 40 | 8 << 8);
        let flat = Shape { row: 0, ..shape };
        assert_eq!(trace.value(Context::UpAndNext, flat, (0, 0)), 39 << 16);
    }
}
