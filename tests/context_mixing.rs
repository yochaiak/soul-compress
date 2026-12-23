//! Version 2 archives: exact reconstruction, stable bytes and refusal of anything else.
//!
//! The inputs are generated, so they say nothing about compression in practice.

use soul_compress::{cm, compress, decode, decompress, verify, Report};
use std::io::{self, Read};

const HEADER: &[u8] = b"SOULCMP\x02\x01\x08\x08";

fn options(input: &[u8], frame_log: u8) -> cm::Options {
    cm::Options {
        frame_log,
        input_bytes: Some(input.len() as u64),
        ..cm::Options::default()
    }
}

fn archive(input: &[u8], frame_log: u8) -> (Vec<u8>, cm::Stats) {
    let mut output = Vec::new();
    let stats = cm::compress(input, &mut output, options(input, frame_log)).unwrap();
    assert_eq!(stats.original_bytes, input.len() as u64);
    assert_eq!(stats.archive_bytes, output.len() as u64);
    (output, stats)
}

fn restore(archive: &[u8], limit: u64) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    decode(archive, &mut output, limit).map(|_| output)
}

/// An archive of one frame with a correct checksum.
fn stored(head: &[u8], body: &[u8]) -> Vec<u8> {
    let covered = [HEADER, head, body].concat();
    let checksum = crc32fast::hash(&covered).to_le_bytes();
    [covered, checksum.to_vec()].concat()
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

fn waveform(samples: i32, big_endian: bool) -> Vec<u8> {
    let mut noise = Noise(11);
    let (mut level, mut slope) = (0, 700);
    (0..samples)
        .flat_map(|_| {
            level += slope;
            slope -= level / 40;
            let sample = (level + (noise.next() % 31) as i32) as i16;
            if big_endian {
                sample.to_be_bytes()
            } else {
                sample.to_le_bytes()
            }
        })
        .collect()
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

fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let mut mixed = sentences(3_000);
    mixed.extend(Noise(3).bytes(1_500));
    mixed.extend(waveform(900, true));
    mixed.extend([0; 2_000]);
    mixed.extend(table(20));
    vec![
        ("one", vec![200]),
        ("sentences", sentences(6_000)),
        ("noise", Noise(5).bytes(2_000)),
        ("little-endian", waveform(3_000, false)),
        ("big-endian", waveform(3_000, true)),
        ("table", table(120)),
        ("zeros", vec![0; 9_000]),
        ("mixed", mixed),
    ]
}

#[test]
fn an_empty_stream_has_stable_framing() {
    let (archive, stats) = archive(&[], 8);
    let expected = [HEADER, b"\x0c\x00", b"\x5d\x1c\x44\x15"].concat();
    assert_eq!(archive, expected);
    assert_eq!((stats.coded_frames, stats.stored_frames), (0, 1));
    assert_eq!(restore(&archive, 0).unwrap(), []);
}

#[test]
fn every_frame_size_restores_every_sample() {
    for (name, input) in samples() {
        for frame_log in [8, 11, 20] {
            let (archive, stats) = archive(&input, frame_log);
            assert_eq!(
                stats.coded_frames + stats.stored_frames,
                input.len().div_ceil(1 << frame_log) as u64
            );
            let mut output = Vec::new();
            let report = decode(&archive[..], &mut output, input.len() as u64).unwrap();
            assert!(output == input, "{name} with frames of 2^{frame_log} bytes");
            assert_eq!(report, Report::V2(stats));
        }
    }
}

#[test]
fn archive_bytes_are_the_same_on_every_platform() {
    let checksums: Vec<_> = samples()
        .iter()
        .map(|(name, input)| {
            let (archive, _) = archive(input, 12);
            (*name, archive.len(), digest(&archive))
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

/// Length and digest of each sample's archive with frames of 4,096 bytes.
const GOLDEN: [(&str, usize, u64); 8] = [
    ("one", 18, 0x3fbb_5475_8186_4285),
    ("sentences", 761, 0x1c45_5bad_2bc6_8c68),
    ("noise", 2_018, 0xf03a_1b08_d3cd_1c4d),
    ("little-endian", 2_797, 0xaf76_5555_920d_c4ea),
    ("big-endian", 2_788, 0x5c00_5c19_e564_bd28),
    ("table", 497, 0x7935_aaed_ee2c_9596),
    ("zeros", 35, 0xb428_6268_9d3b_700b),
    ("mixed", 3_235, 0x310f_dc8b_fb99_2836),
];

#[test]
fn short_reads_and_size_hints_never_change_the_restored_bytes() {
    struct Dribble<'a>(&'a [u8], usize);
    impl Read for Dribble<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.1 = self.1 % 13 + 1;
            let count = self.1.min(buffer.len()).min(self.0.len());
            buffer[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }
    let input = sentences(5_000);
    let (expected, _) = archive(&input, 10);
    let mut dribbled = Vec::new();
    cm::compress(Dribble(&input, 0), &mut dribbled, options(&input, 10)).unwrap();
    assert!(dribbled == expected);
    let mut output = Vec::new();
    decompress(Dribble(&expected, 0), &mut output, 5_000).unwrap();
    assert!(output == input);

    let mut understated = Vec::new();
    let hint = cm::Options {
        input_bytes: Some(1),
        ..options(&input, 10)
    };
    cm::compress(&input[..], &mut understated, hint).unwrap();
    assert!(restore(&understated, 5_000).unwrap() == input);
}

#[test]
fn incompressible_frames_are_stored_and_still_teach_the_model() {
    let noise = Noise(9).bytes(4_096);
    let repeated = [&noise[..], &noise[..]].concat();
    let (archive, stats) = archive(&repeated, 12);
    assert_eq!((stats.stored_frames, stats.coded_frames), (1, 1));
    assert!(archive.len() < 4_096 + 400, "{}", archive.len());
    assert!(restore(&archive, 8_192).unwrap() == repeated);
}

#[test]
fn every_truncation_and_every_damaged_byte_is_refused() {
    let input = sentences(700);
    let (archive, _) = archive(&input, 8);
    for len in 0..archive.len() {
        assert!(restore(&archive[..len], 700).is_err(), "length {len}");
    }
    for index in 0..archive.len() {
        let mut damaged = archive.clone();
        damaged[index] ^= 1 << (index % 8);
        assert!(restore(&damaged, 1 << 20).is_err(), "byte {index}");
    }
    let mut longer = archive;
    longer.push(0);
    assert!(restore(&longer, 700).is_err());
}

#[test]
fn the_checksum_covers_parameters_that_do_not_affect_the_output() {
    let archive = stored(b"\x0c\x05", b"three");
    for index in 0..archive.len() {
        for bit in 0..8 {
            let mut damaged = archive.clone();
            damaged[index] ^= 1 << bit;
            assert!(restore(&damaged, 1 << 20).is_err(), "bit {bit} of {index}");
        }
    }
}

#[test]
fn the_output_limit_is_checked_before_each_frame() {
    let input = sentences(600);
    let (archive, _) = archive(&input, 8);
    assert!(verify(&archive[..], 600).is_ok());
    let mut output = Vec::new();
    assert!(decompress(&archive[..], &mut output, 599).is_err());
    assert!(output == input[..512]);
    output.clear();
    assert!(decompress(&archive[..], &mut output, 255).is_err());
    assert!(output.is_empty());
}

#[test]
fn unknown_parameters_and_second_spellings_are_refused() {
    assert_eq!(
        restore(&stored(b"\x0c\x05", b"three"), 5).unwrap(),
        b"three"
    );
    for (reason, damaged) in [
        ("overlong length", stored(b"\x0c\x85\x00", b"three")),
        ("reserved flag", stored(b"\x8c\x05", b"three")),
        ("unknown context set", stored(b"\x0f\x05", b"three")),
        (
            "sample width without records",
            stored(b"\x1c\x05", b"three"),
        ),
        ("byte order without records", stored(b"\x4c\x05", b"three")),
        (
            "byte order of single bytes",
            stored(b"\x4e\x05\x01\x00", b"three"),
        ),
        (
            "record without an item",
            stored(b"\x0e\x05\x00\x00", b"three"),
        ),
        (
            "item above the limit",
            stored(b"\x0e\x05\x21\x00", b"three"),
        ),
        (
            "item with half a sample",
            stored(b"\x1e\x05\x03\x00", b"three"),
        ),
        (
            "row above the limit",
            stored(b"\x0e\x05\x01\x80\x80\x04", b"three"),
        ),
        ("frame above its size", stored(b"\x0c\x81\x02", &[0; 257])),
        (
            "coded frame that saves nothing",
            stored(b"\x08\x05\x05", b"three"),
        ),
        ("second empty spelling", stored(b"\x0d\x00", b"")),
    ] {
        assert!(restore(&damaged, 1 << 20).is_err(), "{reason}");
    }
    for (index, values) in [(8, [0, 2]), (9, [7, 20]), (10, [7, 21])] {
        for value in values {
            let mut header = stored(b"\x0c\x05", b"three");
            header[index] = value;
            assert!(restore(&header, 5).is_err(), "byte {index} = {value}");
        }
    }

    let input = sentences(100);
    for (level, frame_log) in [(0, 20), (5, 20), (4, 7), (4, 21)] {
        let invalid = cm::Options {
            level,
            frame_log,
            input_bytes: None,
        };
        let error = cm::compress(&input[..], io::sink(), invalid).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn version_1_archives_still_decode_through_the_same_functions() {
    let input = sentences(70_000);
    let mut archive = Vec::new();
    let stats = compress(&input[..], &mut archive).unwrap();
    let mut output = Vec::new();
    let report = decode(&archive[..], &mut output, 70_000).unwrap();
    assert!(output == input);
    assert_eq!(report, Report::V1(stats));
}
