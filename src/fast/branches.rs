//! Reversible transforms for machine code.
//!
//! Calls hold the distance to their target, so calls to one function differ
//! everywhere. With the position added, they become equal.

/// How the bytes of a frame were changed before coding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Transform {
    #[default]
    None,
    X86,
    Arm64,
}

impl Transform {
    /// Replace distances by targets in `data`, which begins at a multiple of
    /// four bytes. Returns how many there were.
    pub(super) fn apply(self, data: &mut [u8], begin: usize) -> usize {
        match self {
            Transform::None => 0,
            Transform::X86 => (0..data.len())
                .rev()
                .map(|place| x86(data, begin, place, u32::wrapping_add))
                .sum(),
            Transform::Arm64 => arm64(data, begin, u32::wrapping_add),
        }
    }

    /// Replace targets by distances in a whole frame.
    pub(super) fn undo(self, data: &mut [u8]) {
        match self {
            Transform::None => 0,
            Transform::X86 => (0..data.len())
                .map(|place| x86(data, 0, place, u32::wrapping_sub))
                .sum(),
            Transform::Arm64 => arm64(data, 0, u32::wrapping_sub),
        };
    }
}

/// The lowest `bits` of `value`, repeated from the highest of them.
fn signed(value: u32, bits: u32) -> u32 {
    let unused = 32 - bits;
    ((value << unused) as i32 >> unused) as u32
}

/// Change the call `e8` or jump `e9` at `place`, if there is one and its 32-bit
/// operand fits into 25 bits. The result fits as well.
///
/// Operands may overlap other opcodes, so that places must be undone in the
/// opposite order.
#[inline(always)]
fn x86(data: &mut [u8], begin: usize, place: usize, change: impl Fn(u32, u32) -> u32) -> usize {
    let Some([opcode, operand @ ..]) = data[place..].first_chunk_mut::<5>() else {
        return 0;
    };
    let number = u32::from_le_bytes(*operand);
    if *opcode & 0xfe != 0xe8 || signed(number, 25) != number {
        return 0;
    }
    let position = (begin + place) as u32;
    *operand = signed(change(number, position), 25).to_le_bytes();
    1
}

/// `bl` with its distance in instructions, and `adrp` with its distance in
/// pages if that fits into 18 bits.
fn arm64(data: &mut [u8], begin: usize, change: impl Fn(u32, u32) -> u32) -> usize {
    let mut count = 0;
    for (index, code) in (begin as u32 / 4..).zip(data.as_chunks_mut::<4>().0) {
        let word = u32::from_le_bytes(*code);
        let changed = if word >> 26 == 0x25 {
            0x25 << 26 | change(word, index) & 0x3ff_ffff
        } else if word & 0x9f00_0000 == 0x9000_0000 {
            let pages = signed(word >> 29 & 3 | (word >> 5 & 0x7_ffff) << 2, 21);
            if signed(pages, 18) != pages {
                continue;
            }
            let pages = signed(change(pages, index >> 10), 18);
            word & 0x9f00_001f | (pages & 3) << 29 | (pages >> 2 & 0x7_ffff) << 5
        } else {
            continue;
        };
        *code = changed.to_le_bytes();
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::Transform;

    /// Bytes that contain many opcodes, with operands of every size.
    fn code(seed: u32, len: usize) -> Vec<u8> {
        let mut state = seed;
        let mut next = || {
            state = state.wrapping_mul(0x9e37_79b1).wrapping_add(0x7f4a_7c15);
            (state >> 24) as u8
        };
        let special = [0xe8, 0xe9, 0, 0xff, 0x97, 0x94, 0x90, 0xb0, 0xd0, 1];
        (0..len)
            .map(|_| match next() {
                pick if pick < 200 => special[usize::from(pick) % special.len()],
                _ => next(),
            })
            .collect()
    }

    #[test]
    fn transforms_restore_every_byte() {
        for transform in [Transform::None, Transform::X86, Transform::Arm64] {
            for len in [0, 1, 3, 4, 5, 6, 7, 8, 9, 63, 4096, 100_003] {
                let original = code(len as u32, len);
                let mut data = original.clone();
                transform.apply(&mut data, 0);
                assert!(len < 4096 || (data == original) == (transform == Transform::None));
                transform.undo(&mut data);
                assert_eq!(data, original);
            }
        }
    }

    #[test]
    fn a_part_changes_like_the_whole() {
        let mut whole = [code(1, 4096), vec![0; 8], code(2, 4096)].concat();
        for transform in [Transform::X86, Transform::Arm64] {
            let mut part = whole[4104..].to_vec();
            assert!(transform.apply(&mut part, 4104) > 50);
            transform.apply(&mut whole, 0);
            assert!(whole.ends_with(&part));
            transform.undo(&mut whole);
        }
    }

    #[test]
    fn calls_to_one_target_become_equal() {
        let mut x86 = vec![0x90; 64];
        for (position, distance) in [(3, 1000), (20, 983), (40, 963)] {
            x86[position] = 0xe8;
            x86[position + 1..position + 5].copy_from_slice(&i32::to_le_bytes(distance));
        }
        assert_eq!(Transform::X86.apply(&mut x86, 0), 3);
        assert_eq!(x86[4..8], x86[21..25]);
        assert_eq!(x86[4..8], x86[41..45]);

        let mut arm64 = Vec::new();
        for index in 0..4u32 {
            arm64.extend((0x9400_0000 | (500 - index)).to_le_bytes());
        }
        assert_eq!(Transform::Arm64.apply(&mut arm64, 0), 4);
        assert_eq!(arm64[..4], arm64[12..]);
    }
}
