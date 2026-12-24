//! What the fast model remembers about the bytes before the current one.
//!
//! A context is one of sixteen summaries of the past, reduced by a mask.
//! `docs/FORMAT.md` numbers the contexts.

/// Number of summaries, some of which are unused.
pub(super) const SOURCES: usize = 16;
const FIELDS: usize = 64;
const MIX: u64 = 0x2f0b_4c47_2f0b_4c47;
const PAIR: u64 = 0x1234_5678_9abc_def1;

const LAST: u8 = 0;
const WORD: u8 = 1;
const WORD_PAIR: u8 = 2;
const WORD_GAP: u8 = 3;
const AFTER: u8 = 4;
const CLASSES: u8 = 5;
const PLACE: u8 = 6;
const LINE: u8 = 7;
const MARKS: u8 = 8;
const FIELD: u8 = 9;
const CELL: u8 = 10;
const ROW: u8 = 11;
const ITEM: u8 = 12;
const SLOPE: u8 = 13;

/// A summary and the bits of it that a context keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Context {
    pub source: u8,
    pub mask: u64,
}

/// The context with this number, if there is one.
pub(super) const fn context(number: u8) -> Option<Context> {
    let (source, mask) = match number {
        0 => (LAST, 0),
        1..=7 => (LAST, (1 << (8 * number)) - 1),
        8 => (LAST, !0),
        9 => (WORD, !0),
        10 => (WORD_PAIR, !0),
        11 => (LAST, 0xff00),
        12 => (LAST, 0xff_ff00),
        13 => (LAST, 0xff_0000),
        14 => (LAST, 0xff00_0000),
        15 => (LAST, 0xff_00ff),
        16 => (LAST, 0xf0_f0ff),
        17 => (LAST, 0xf0f0_f0f0),
        18 => (LAST, 0xe0e0_e0e0_e0e0),
        19 => (LAST, 0xffff_0000),
        20 => (PLACE, 0xff_0000_0003),
        21 => (LAST, 0xf0_ffff),
        23 => (WORD_GAP, !0),
        24 => (AFTER, 0xff_ffff),
        25 => (AFTER, 0xffff_ff00_0000),
        26 => (AFTER, 0xff_ffff_0000_0000),
        27 => (CLASSES, 0xff_ffff),
        28 => (LINE, 0xffff),
        29 => (MARKS, !0),
        30 => (PLACE, 0xff0f),
        31 => (LAST, 0xffff_0000_ffff),
        32 => (LAST, 0xff00_ff00),
        40 => (ROW, 0xffff_0000_0000_00ff),
        41 => (ROW, 0xff00_ffff),
        42 => (ROW, 0xff00_0000_00ff),
        43 => (ROW, 0xffff_0000_0000_ff00),
        44 => (ROW, 0xffff),
        45 => (ROW, 0xff_ffff),
        46 => (ROW, 0xff_0000_ffff),
        47 => (ROW, 0xffff_0000_00ff_ff00),
        48 => (SLOPE, 0xff_ffff),
        49 => (ITEM, 0xffff),
        50 => (ITEM, 0xff_ffff),
        51 => (ITEM, 0xff_ff00_00ff),
        52 => (ITEM, 0xff00_ffff),
        53 => (SLOPE, 0xffff_0000_00ff),
        54 => (ITEM, 0xff00_0000_ffff),
        55 => (ITEM, 0xff00_00ff),
        56 => (FIELD, !0),
        57 => (CELL, 0xff_ffff),
        58 => (LINE, 0xffff_ffff_00ff_0000),
        59 => (PLACE, 0xff_ff03),
        60 => (AFTER, 0xffff),
        61 => (CLASSES, 0xff00_0fff),
        62 => (LAST, 0xdfdf_dfdf),
        63 => (LAST, 0xffff_ff00),
        _ => return None,
    };
    Some(Context { source, mask })
}

/// Whether a summary depends on the length of items or of rows.
pub(super) const fn needs_lengths(source: u8) -> [bool; 2] {
    [
        source == ITEM || source == SLOPE,
        source == ROW || source == ITEM || source == SLOPE,
    ]
}

/// Record structure of a frame; a length of zero means there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Lengths {
    pub item: usize,
    pub row: usize,
}

/// The summaries and what is needed to keep them up to date.
pub(super) struct History {
    wanted: u32,
    lengths: Lengths,
    last: u64,
    word: u64,
    earlier: [u64; 2],
    after_one: [u32; 256],
    after_two: Vec<u32>,
    classes: u32,
    marks: u32,
    phase: usize,
    column: usize,
    line: usize,
    line_above: usize,
    line_start: u32,
    field: usize,
    field_hash: u64,
    field_begin: usize,
    fields: [usize; FIELDS],
    fields_above: [usize; FIELDS],
}

impl History {
    /// `sources` lists the summaries that will be read.
    pub(super) fn new(sources: impl Iterator<Item = u8>, lengths: Lengths) -> Self {
        let wanted = sources.fold(0, |wanted, source| wanted | 1 << source);
        let mut history = History {
            wanted,
            lengths,
            last: 0,
            word: 0,
            earlier: [0; 2],
            after_one: [0; 256],
            after_two: vec![0; if wanted >> AFTER & 1 == 1 { 1 << 16 } else { 1 }],
            classes: 0,
            marks: 0,
            phase: 0,
            column: 0,
            line: 0,
            line_above: 0,
            line_start: 0,
            field: 0,
            field_hash: 0,
            field_begin: 0,
            fields: [0; FIELDS],
            fields_above: [0; FIELDS],
        };
        history.restart(&[]);
        history
    }

    /// Begin at the end of `data` without a word, a line or a field. What
    /// followed earlier bytes stays known.
    pub(super) fn restart(&mut self, data: &[u8]) {
        let next = data.len();
        self.last = data[next.saturating_sub(8)..]
            .iter()
            .fold(0, |last, &byte| last << 8 | u64::from(byte));
        (self.word, self.earlier) = (0, [0; 2]);
        (self.classes, self.marks) = (0, 0);
        self.phase = next.checked_rem(self.lengths.item).unwrap_or(0);
        self.column = next.checked_rem(self.lengths.row).unwrap_or(0);
        (self.line, self.line_above, self.line_start) = (next, next, 0);
        (self.fields, self.fields_above) = ([0; FIELDS], [0; FIELDS]);
        self.begin_field(0, next);
    }

    #[inline(always)]
    fn wants(&self, sources: u32) -> bool {
        self.wanted & sources != 0
    }

    /// The last eight bytes, the latest in the lowest bits.
    #[inline(always)]
    pub(super) fn last(&self) -> u64 {
        self.last
    }

    /// Summaries of `data`, all of which has been appended.
    #[inline(always)]
    pub(super) fn summarize(&self, data: &[u8], sources: &mut [u64; SOURCES]) {
        let last = self.last;
        let one = last & 0xff;
        sources[usize::from(LAST)] = last;
        if self.wants(1 << WORD | 1 << WORD_PAIR | 1 << WORD_GAP) {
            sources[usize::from(WORD)] = self.word;
            sources[usize::from(WORD_PAIR)] = self.word ^ self.earlier[0].wrapping_mul(PAIR);
            sources[usize::from(WORD_GAP)] = self.word ^ self.earlier[1].wrapping_mul(PAIR);
        }
        if self.wants(1 << AFTER) {
            let after_one = u64::from(self.after_one[one as usize] & 0xff_ffff);
            let after_two = u64::from(self.after_two[last as usize & 0xffff]);
            sources[usize::from(AFTER)] = after_one | one << 24 | after_two << 32;
        }
        if self.wants(1 << CLASSES | 1 << MARKS) {
            sources[usize::from(CLASSES)] = u64::from(self.classes & 0xff_ffff) | one << 24;
            sources[usize::from(MARKS)] = u64::from(self.marks) | self.word << 32;
        }
        if self.wants(1 << PLACE) {
            sources[usize::from(PLACE)] = data.len() as u64 & 0xff | last << 8;
        }
        if self.wants(1 << LINE) {
            let column = data.len() - self.line;
            let above = self.line_above + column;
            let above = if above < self.line {
                u64::from(data[above])
            } else {
                0
            };
            sources[usize::from(LINE)] =
                column.min(255) as u64 | above << 8 | one << 16 | u64::from(self.line_start) << 32;
        }
        if self.wants(1 << FIELD | 1 << CELL) {
            sources[usize::from(FIELD)] = self.field_hash ^ (self.field as u64) << 48;
            sources[usize::from(CELL)] = self.field_above(data) | one << 16;
        }
        if self.wants(1 << ROW | 1 << ITEM | 1 << SLOPE) {
            self.summarize_records(data, sources);
        }
    }

    #[inline(always)]
    fn summarize_records(&self, data: &[u8], sources: &mut [u64; SOURCES]) {
        let Lengths { item, row } = self.lengths;
        // A distance of zero wraps around and reads nothing.
        let back = |distance: usize| match data.get(data.len().wrapping_sub(distance)) {
            Some(&byte) => u64::from(byte),
            None => 0,
        };
        let one = self.last & 0xff;
        let two = self.last >> 8 & 0xff;
        let phase = self.phase as u64;
        let up = back(row);
        if self.wants(1 << ROW) {
            sources[usize::from(ROW)] = up
                | one << 8
                | two << 16
                | back(row.saturating_sub(1)) << 24
                | back(row + 1) << 32
                | back(2 * row) << 40
                | (self.column as u64) << 48;
        }
        let left = back(item);
        let left_two = back(2 * item);
        sources[usize::from(ITEM)] =
            phase | left << 8 | left_two << 16 | one << 24 | two << 32 | up << 40;
        if self.wants(1 << SLOPE) {
            let up_left = if row > 0 { back(row + item) } else { 0 };
            let plane = (up + left).wrapping_sub(up_left) & 0xff;
            let slope = left.wrapping_sub(up_left) & 0xf8;
            let line = (2 * left).wrapping_sub(left_two).wrapping_add(256) & 0x3ff;
            sources[usize::from(SLOPE)] = phase | plane << 8 | slope << 16 | line << 32;
        }
    }

    /// The next two bytes of the same field one line above.
    #[inline(always)]
    fn field_above(&self, data: &[u8]) -> u64 {
        let begin = self.fields_above[self.field.min(FIELDS - 1)];
        if begin == 0 {
            return 0;
        }
        let aligned = begin - 1 + (data.len() - self.field_begin);
        let byte = |at: usize| {
            if at < self.line {
                u64::from(data[at])
            } else {
                0
            }
        };
        byte(aligned) | byte(aligned + 1) << 8
    }

    /// Append the byte that ends before position `next`.
    #[inline(always)]
    pub(super) fn append(&mut self, byte: u8, next: usize) {
        if self.wants(1 << AFTER) {
            let after = &mut self.after_one[self.last as usize & 0xff];
            *after = *after << 8 | u32::from(byte);
            let after = &mut self.after_two[self.last as usize & 0xffff];
            *after = *after << 8 | u32::from(byte);
        }
        self.last = self.last << 8 | u64::from(byte);
        let class = CLASS[usize::from(byte)];
        if self.wants(1 << CLASSES | 1 << MARKS) {
            self.classes = self.classes << 3 | u32::from(class);
        }
        if self.wants(1 << WORD | 1 << WORD_PAIR | 1 << WORD_GAP | 1 << MARKS) {
            self.append_text(byte, class);
        }
        if self.wants(1 << ROW | 1 << ITEM | 1 << SLOPE) {
            self.phase = step(self.phase, self.lengths.item);
            self.column = step(self.column, self.lengths.row);
        }
        if self.wants(1 << LINE | 1 << FIELD | 1 << CELL) {
            self.append_line(byte, next);
        }
    }

    #[inline(always)]
    fn append_text(&mut self, byte: u8, class: u8) {
        // Letters in either case and all bytes from 128 make up words.
        let inside = 0b1000_0110u32 >> class & 1 == 1;
        let lower = u64::from(byte) | u64::from(class == 2) << 5;
        let longer = self.word.wrapping_add(lower + 1).wrapping_mul(MIX);
        let ended = !inside && self.word != 0;
        let [one, two] = self.earlier;
        self.earlier = if ended { [self.word, one] } else { [one, two] };
        self.word = if inside { longer } else { 0 };
        // Digits, letters and high bytes are no marks.
        let mark = 0b1000_1110u32 >> class & 1 == 0;
        let marks = self.marks << 8 | u32::from(byte);
        self.marks = if mark { marks } else { self.marks };
    }

    #[inline(always)]
    fn append_line(&mut self, byte: u8, next: usize) {
        if byte == b'\n' {
            self.line_above = self.line;
            self.line = next;
            self.line_start = 0;
            self.fields_above = self.fields;
            self.fields = [0; FIELDS];
            self.begin_field(0, next);
            return;
        }
        if next - self.line <= 4 {
            self.line_start = self.line_start << 8 | u32::from(byte);
        }
        if matches!(byte, b',' | b';' | b'\t' | b'|') {
            self.begin_field(self.field + 1, next);
        } else {
            let longer = self.field_hash.wrapping_add(u64::from(byte) + 1);
            self.field_hash = longer.wrapping_mul(MIX);
        }
    }

    fn begin_field(&mut self, field: usize, begin: usize) {
        self.field = field;
        self.field_hash = 0;
        self.field_begin = begin;
        if let Some(place) = self.fields.get_mut(field) {
            *place = begin + 1;
        }
    }
}

/// The next position in a cycle of `length`, or zero without a cycle.
#[inline(always)]
fn step(position: usize, length: usize) -> usize {
    if position + 1 >= length {
        0
    } else {
        position + 1
    }
}

/// Kind of character: other, lower case, upper case, digit, blank, line end,
/// control and high.
const CLASS: [u8; 256] = {
    let mut classes = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        classes[byte] = match byte as u8 {
            b'a'..=b'z' => 1,
            b'A'..=b'Z' => 2,
            b'0'..=b'9' => 3,
            b' ' | b'\t' => 4,
            b'\n' | b'\r' => 5,
            0..=31 => 6,
            128..=255 => 7,
            _ => 0,
        };
        byte += 1;
    }
    classes
};
