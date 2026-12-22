use soul_compress::{compress, decompress, verify, Stats, BLOCK_BYTES};
use soul_runtime::{Scope, STEPS};
use std::io::{self, Read};

const EMPTY: [u8; 16] = *b"SOULCMP\x01\x00\x00\x00\x00\x00\x00\x00\x00";

#[test]
fn empty_archive_has_stable_framing() {
    let mut archive = Vec::new();
    let stats = compress(&[][..], &mut archive).unwrap();
    assert_eq!(archive, EMPTY);
    assert_eq!(stats, verify(&archive[..], 0).unwrap());
    assert_eq!(
        stats,
        Stats {
            original_bytes: 0,
            archive_bytes: 16,
            literal_blocks: 0,
            scope_blocks: 0
        }
    );
}

#[test]
fn exact_scope_records_and_arbitrary_bytes_use_separate_blocks() {
    let mut source = trajectory(BLOCK_BYTES / 16);
    source.extend_from_slice(&[0x65, 0xe2, 0x00, 0x71, 0x02]);

    let mut archive = Vec::new();
    let stats = compress(source.as_slice(), &mut archive).unwrap();
    assert_eq!(stats.scope_blocks, 1);
    assert_eq!(stats.literal_blocks, 1);
    assert_eq!(stats.archive_bytes, 16 + 9 + 512 + 9 + 5);
    assert_eq!(stats.archive_bytes, archive.len() as u64);

    let mut decoded = Vec::new();
    assert_eq!(
        stats,
        decompress(&archive[..], &mut decoded, source.len() as u64).unwrap()
    );
    assert_eq!(decoded, source);

    assert!(verify(&archive[..], source.len() as u64 - 1).is_err());
    let mut repeated = Vec::new();
    compress(&source[..], &mut repeated).unwrap();
    assert_eq!(archive, repeated);
}

#[test]
fn exact_lengths_and_determinism_survive_short_reads() {
    let mut rng = 0x1aae_1f92_7f30_7503u64;
    for len in [
        0,
        1,
        15,
        16,
        17,
        255,
        BLOCK_BYTES - 1,
        BLOCK_BYTES,
        BLOCK_BYTES + 1,
        BLOCK_BYTES * 2,
    ] {
        let source: Vec<_> = (0..len)
            .map(|_| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                (rng >> 56) as u8
            })
            .collect();

        let mut archive = Vec::new();
        compress(Fragments(&source), &mut archive).unwrap();
        let mut from_slice = Vec::new();
        compress(source.as_slice(), &mut from_slice).unwrap();
        assert_eq!(archive, from_slice, "input length {len}");

        let mut decoded = Vec::new();
        let stats = decompress(Fragments(&archive), &mut decoded, len as u64).unwrap();
        assert_eq!(stats.archive_bytes, archive.len() as u64);
        assert_eq!(stats.original_bytes, len as u64);
        assert_eq!(source, decoded);
    }
}

#[test]
fn invalid_framing_and_reconstruction_are_rejected() {
    let source = trajectory(21);
    let mut archive = Vec::new();
    let stats = compress(source.as_slice(), &mut archive).unwrap();
    assert_eq!(stats.scope_blocks, 1);
    assert_eq!(stats.archive_bytes, 28);

    for end in 0..archive.len() {
        assert!(verify(&archive[..end], 1024).is_err(), "truncated to {end}");
    }

    for (offset, replacement) in [
        (7, 2),
        (8, 17),
        (12, 9),
        (13, archive[13] ^ 1),
        (15, archive[15] | 0x80),
        (16, archive[16] ^ 1),
        (27, archive[27] ^ 1),
    ] {
        let mut changed = archive.clone();
        changed[offset] = replacement;
        assert!(verify(&changed[..], 1024).is_err(), "changed byte {offset}");
    }

    let mut trailing = archive.clone();
    trailing.push(0);
    assert!(verify(&trailing[..], 1024).is_err());

    let mut with_extra_block = archive[..20].to_vec();
    with_extra_block.extend_from_slice(&archive[8..]);
    assert!(verify(&with_extra_block[..], 1024).is_err());

    let mut oversize = archive;
    oversize[8..12].copy_from_slice(&(BLOCK_BYTES as u32 + 1).to_le_bytes());
    assert!(verify(&oversize[..], u64::MAX).is_err());
}

fn trajectory(records: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut channel = Scope::default();
    for n in 0..records {
        if n % STEPS == 0 {
            channel = Scope::default();
        }
        channel.push(n % 5 < 2).unwrap();
        bytes.extend_from_slice(&(channel.readout().first() as i64).to_le_bytes());
        bytes.extend_from_slice(&(channel.readout().second() as i64).to_le_bytes());
    }
    bytes
}

struct Fragments<'a>(&'a [u8]);

impl Read for Fragments<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let len = buffer.len().min(3);
        self.0.read(&mut buffer[..len])
    }
}
