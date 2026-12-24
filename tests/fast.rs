//! Version 3 archives: exact reconstruction, stable bytes and refusal of anything else.
//!
//! The inputs are generated, so they say nothing about compression in practice.

use soul_compress::fast::{compress, Options, Stats};
use soul_compress::{cm, decode, decode_with_threads, decompress, verify, Report};
use std::io::{self, Read};

const HEADER: &[u8] = b"SOULCMP\x03\x01\x10";
const FRAME: usize = 1 << 16;

fn options(level: u8, threads: usize) -> Options {
    Options {
        level,
        frame_log: 16,
        threads,
    }
}

fn archive(input: &[u8], options: Options) -> (Vec<u8>, Stats) {
    let mut output = Vec::new();
    let stats = compress(input, &mut output, options).unwrap();
    assert_eq!(stats.original_bytes, input.len() as u64);
    assert_eq!(stats.archive_bytes, output.len() as u64);
    (output, stats)
}

fn restore(archive: &[u8], limit: u64) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    decode(archive, &mut output, limit).map(|_| output)
}

/// An archive of one frame with a correct checksum.
fn sealed(head: &[u8], body: &[u8], decoded: &[u8]) -> Vec<u8> {
    let covered = [HEADER, head, decoded].concat();
    let checksum = crc32fast::hash(&covered).to_le_bytes();
    [HEADER, head, body, &checksum].concat()
}

/// A small deterministic generator (xorshift).
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| (self.next() >> 24) as u8).collect()
    }
}

fn sentences(len: usize) -> Vec<u8> {
    const WORDS: [&str; 12] = [
        "the", "archive", "keeps", "every", "Byte", "and", "a", "model", "learns", "what", "comes",
        "next",
    ];
    let mut noise = Noise(7);
    let mut text = String::new();
    while text.len() < len {
        text.push_str(WORDS[noise.next() as usize % WORDS.len()]);
        text.push_str(match noise.next() % 9 {
            0 => ",\t",
            1 => ".\n",
            _ => " ",
        });
    }
    text.truncate(len);
    text.into_bytes()
}

/// Rows of 60 bytes: a counter, a slowly changing 32-bit value, a label and a gradient.
fn table(rows: u32) -> Vec<u8> {
    let mut output = Vec::new();
    for row in 0..rows {
        output.extend_from_slice(&row.to_le_bytes());
        output.extend_from_slice(&(1_000_000 + row * row % 5_000).to_le_bytes());
        output.extend_from_slice(b"item\0\0\0\0");
        output.extend((0..44).map(|column| (row * 3 + column * 5) as u8));
    }
    output
}

/// Short instructions and many calls of a few functions.
fn code(calls: usize, arm64: bool) -> Vec<u8> {
    let mut noise = Noise(13);
    let mut output = Vec::new();
    for _ in 0..calls {
        let target = noise.next() % 12 * 512;
        if arm64 {
            let index = output.len() as u32 / 4;
            let distance = (target / 4).wrapping_sub(index) & 0x3ff_ffff;
            output.extend((0x9400_0000 | distance).to_le_bytes());
            output.extend((0xaa00_03e0 | (noise.next() % 8) << 16).to_le_bytes());
        } else {
            output.extend([0x48, 0x89, 0xc0 | (noise.next() % 8) as u8, 0xe8]);
            let next = output.len() as u32 + 4;
            output.extend(target.wrapping_sub(next).to_le_bytes());
        }
    }
    output
}

fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let mut mixed = sentences(30_000);
    mixed.extend(Noise(3).bytes(150_000));
    mixed.extend([0; 50_000]);
    mixed.extend(table(400));
    vec![
        ("one", vec![200]),
        ("sentences", sentences(70_000)),
        ("noise", Noise(5).bytes(2_000)),
        ("table", table(1_200)),
        ("zeros", vec![0; 90_000]),
        ("x86", code(3_000, false)),
        ("arm64", code(3_000, true)),
        ("mixed", mixed),
    ]
}

#[test]
fn an_empty_stream_has_stable_framing() {
    let (archive, stats) = archive(&[], options(1, 1));
    assert_eq!(archive, sealed(b"\x03\x00", b"", b""));
    assert_eq!((stats.coded_frames, stats.stored_frames), (0, 1));
    assert_eq!(restore(&archive, 0).unwrap(), []);
}

#[test]
fn every_level_and_number_of_threads_restores_every_sample() {
    for (name, input) in samples() {
        for level in 1..=Options::MAX_LEVEL {
            let (archive, stats) = archive(&input, options(level, 1));
            let frames = input.len().div_ceil(FRAME) as u64;
            assert_eq!(stats.coded_frames + stats.stored_frames, frames);
            for threads in [2, 5] {
                let mut other = Vec::new();
                compress(&input[..], &mut other, options(level, threads)).unwrap();
                assert!(other == archive, "{name} with {threads} threads");
            }
            for threads in [1, 3] {
                let mut output = Vec::new();
                let limit = input.len() as u64;
                let report = decode_with_threads(&archive[..], &mut output, limit, threads);
                assert_eq!(report.unwrap(), Report::V3(stats));
                assert!(output == input, "{name} at level {level}");
            }
        }
    }
}

#[test]
fn one_frame_holds_what_several_would() {
    let input = [
        sentences(90_000),
        code(4_000, false),
        Noise(1).bytes(70_000),
    ]
    .concat();
    let whole = Options {
        frame_log: 20,
        ..options(1, 1)
    };
    let (archive, stats) = archive(&input, whole);
    assert_eq!((stats.coded_frames, stats.stored_frames), (1, 0));
    assert!(restore(&archive, input.len() as u64).unwrap() == input);
}

#[test]
fn archive_bytes_are_the_same_on_every_platform() {
    let checksums: Vec<_> = samples()
        .iter()
        .flat_map(|(name, input)| {
            (1..=Options::MAX_LEVEL).map(move |level| {
                let (archive, _) = archive(input, options(level, 1));
                (*name, level, archive.len(), digest(&archive))
            })
        })
        .collect();
    assert_eq!(checksums, GOLDEN);
}

/// 64-bit FNV-1a. An archive ends in its own CRC-32, which makes that a poor digest of it.
fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Length and digest of each sample's archive at each level.
const GOLDEN: [(&str, u8, usize, u64); 16] = [
    ("one", 1, 17, 0x9e65_e9d4_f0b8_1aa1),
    ("one", 2, 17, 0x9e65_e9d4_f0b8_1aa1),
    ("sentences", 1, 7944, 0x4e75_ca92_f5f3_83f5),
    ("sentences", 2, 70022, 0xc80c_27e4_8a1a_e9e8),
    ("noise", 1, 2017, 0x5a24_3c55_8b14_ea2e),
    ("noise", 2, 2017, 0x5a24_3c55_8b14_ea2e),
    ("table", 1, 3261, 0x9427_9f80_7999_810c),
    ("table", 2, 72022, 0xe9a5_0d47_3d36_c10d),
    ("zeros", 1, 125, 0x6bc4_8fed_0fe3_943b),
    ("zeros", 2, 90023, 0xb18d_3423_7d9d_0b52),
    ("x86", 1, 2734, 0x8185_627e_5248_76d0),
    ("x86", 2, 24018, 0xb667_19ce_6ab1_da9f),
    ("arm64", 1, 2738, 0x62ff_f3ad_0124_db53),
    ("arm64", 2, 24018, 0x8898_ec4b_b1ed_cc64),
    ("mixed", 1, 155524, 0x5f0d_0f41_a7f1_2810),
    ("mixed", 2, 254033, 0x7971_e2cf_da8c_7d56),
];

#[test]
fn short_reads_never_change_the_result() {
    struct Dribble<'a>(&'a [u8], usize);
    impl Read for Dribble<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.1 = self.1 % 1301 + 1;
            let count = self.1.min(buffer.len()).min(self.0.len());
            buffer[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }
    let input = sentences(70_000);
    let (expected, _) = archive(&input, options(1, 1));
    let mut dribbled = Vec::new();
    compress(Dribble(&input, 0), &mut dribbled, options(1, 2)).unwrap();
    assert!(dribbled == expected);
    let mut output = Vec::new();
    decompress(Dribble(&expected, 0), &mut output, 70_000).unwrap();
    assert!(output == input);
}

#[test]
fn incompressible_data_costs_little_and_hides_nothing_behind_it() {
    let noise = Noise(9).bytes(3 * FRAME);
    let whole = Options {
        frame_log: 20,
        ..options(1, 1)
    };
    let (stored, stats) = archive(&noise, whole);
    assert_eq!((stats.stored_frames, stats.coded_frames), (1, 0));
    assert!(stored.len() < noise.len() + 20);

    let text = sentences(20_000);
    let (alone, _) = archive(&text, whole);
    let around = [&noise[..], &text, &noise].concat();
    let (archive, stats) = archive(&around, whole);
    assert_eq!((stats.stored_frames, stats.coded_frames), (0, 1));
    assert!(archive.len() < 2 * noise.len() + alone.len() + FRAME / 2);
    assert!(restore(&archive, around.len() as u64).unwrap() == around);
}

#[test]
fn branches_of_both_architectures_are_transformed() {
    for (transform, arm64) in [(1, false), (2, true)] {
        let input = code(6_000, arm64);
        let (archive, _) = archive(&input, options(1, 1));
        assert_eq!(archive[HEADER.len()] >> 4, transform);
        assert!(restore(&archive, input.len() as u64).unwrap() == input);
    }
}

#[test]
fn every_truncation_and_every_damaged_byte_is_refused() {
    let input = sentences(500);
    let (archive, stats) = archive(&input, options(1, 1));
    assert_eq!(stats.coded_frames, 1);
    for len in 0..archive.len() {
        assert!(restore(&archive[..len], 500).is_err(), "length {len}");
    }
    for index in 0..archive.len() {
        let mut damaged = archive.clone();
        damaged[index] ^= 1 << (index % 8);
        assert!(restore(&damaged, 1 << 20).is_err(), "byte {index}");
    }
    let mut longer = archive;
    longer.push(0);
    assert!(restore(&longer, 500).is_err());
}

#[test]
fn frames_before_a_damaged_one_are_delivered() {
    let input = sentences(4 * FRAME);
    let (mut archive, _) = archive(&input, options(1, 1));
    let place = archive.len() * 5 / 8;
    archive[place] ^= 4;
    for threads in [1, 4] {
        let mut output = Vec::new();
        assert!(decode_with_threads(&archive[..], &mut output, u64::MAX, threads).is_err());
        assert!(output == input[..2 * FRAME]);
    }
}

#[test]
fn the_output_limit_is_checked_before_each_frame() {
    let input = sentences(2 * FRAME + 100);
    let (archive, _) = archive(&input, options(1, 1));
    let len = input.len() as u64;
    assert!(verify(&archive[..], len).is_ok());
    for threads in [1, 3] {
        let mut output = Vec::new();
        assert!(decode_with_threads(&archive[..], &mut output, len - 1, threads).is_err());
        assert!(output == input[..2 * FRAME]);
        output.clear();
        assert!(decode_with_threads(&archive[..], &mut output, 9, threads).is_err());
        assert!(output.is_empty());
    }
}

#[test]
fn unknown_parameters_and_second_spellings_are_refused() {
    let three = b"three";
    assert_eq!(
        restore(&sealed(b"\x03\x05", three, three), 5).unwrap(),
        three
    );
    for (reason, head) in [
        ("overlong length", &b"\x03\x85\x00"[..]),
        ("large model without a model", b"\x07\x05"),
        ("reserved flag", b"\x0b\x05"),
        ("transform of a stored frame", b"\x13\x05"),
    ] {
        assert!(restore(&sealed(head, three, three), 9).is_err(), "{reason}");
    }
    let empty = |head| sealed(head, b"", b"");
    assert!(restore(&empty(b"\x02\x00"), 9).is_err());
    let large = vec![1; FRAME + 1];
    assert!(restore(&sealed(b"\x03\x81\x80\x04", &large, &large), 1 << 20).is_err());
    for (index, values) in [(8, [0, 2]), (9, [15, 25])] {
        for value in values {
            let mut header = sealed(b"\x03\x05", three, three);
            header[index] = value;
            assert!(restore(&header, 5).is_err(), "byte {index} = {value}");
        }
    }

    // The head of a coded frame: flags, length, item, row and then contexts.
    let input = sentences(300);
    let (archive, _) = archive(&input, options(1, 1));
    let begin = HEADER.len();
    let row = if archive[begin + 4] < 128 { 1 } else { 2 };
    let contexts = begin + 4 + row;
    for (reason, index, value) in [
        ("unknown transform", begin, 0x32),
        ("reserved flag", begin, 0x0a),
        ("no item", begin + 3, 0),
        ("unknown context", contexts, 22),
        ("a match without a context", contexts + 8, 0),
        ("a match by another source", contexts + 8, 9),
        ("unknown direct context", contexts + 11, 200),
    ] {
        let mut damaged = archive.clone();
        damaged[index] = value;
        let error = restore(&damaged, 300).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{reason}");
        assert_ne!(error.to_string(), "frame checksum mismatch", "{reason}");
    }

    for (level, frame_log) in [(0, 20), (3, 20), (1, 15), (1, 25)] {
        let invalid = Options {
            level,
            frame_log,
            threads: 1,
        };
        let error = compress(&input[..], io::sink(), invalid).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn older_archives_still_decode_through_the_same_functions() {
    let input = sentences(70_000);
    let mut first = Vec::new();
    let first_stats = soul_compress::compress(&input[..], &mut first).unwrap();
    let mut second = Vec::new();
    let small = cm::Options {
        level: 1,
        ..cm::Options::default()
    };
    let second_stats = cm::compress(&input[..], &mut second, small).unwrap();
    for (archive, expected) in [
        (first, Report::V1(first_stats)),
        (second, Report::V2(second_stats)),
    ] {
        let mut output = Vec::new();
        let report = decode_with_threads(&archive[..], &mut output, 70_000, 4).unwrap();
        assert!(output == input);
        assert_eq!(report, expected);
    }
}
