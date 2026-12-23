#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use soul_compress::{cm, compress, decode, Report};

const DEFAULT_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
const USAGE: &str = "Usage:
  soul-compress compress INPUT [-o ARCHIVE] [METHOD]
  soul-compress decompress ARCHIVE [-o OUTPUT] [--max-output BYTES]
  soul-compress verify ARCHIVE [--max-output BYTES]
  soul-compress inspect ARCHIVE [--max-output BYTES]
  soul-compress analyze INPUT [METHOD]
  soul-compress benchmark DIRECTORY [METHOD]

METHOD:
  --method scope             version 1 archive with Scope and literal blocks (default)
  --method cm [--level 1-4]  version 2 archive with an online-learned context-mixing
                             model; about 0.5 MB/s, with 70 to 250 MiB of memory for
                             levels 1 to 4 (default 4)";

#[derive(Clone, Copy)]
enum Method {
    Scope,
    ContextMixing(u8),
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

struct TemporaryFile(PathBuf);

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn publish(
    destination: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<Report>,
) -> io::Result<Report> {
    let directory = destination.parent().unwrap_or_else(|| Path::new("."));
    if destination.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "output already exists",
        ));
    }
    for attempt in 0..100 {
        let path = directory.join(format!(
            ".soul-compress-{}-{attempt}.tmp",
            std::process::id()
        ));
        let file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let temp = TemporaryFile(path);
        let mut writer = BufWriter::new(file);
        let report = write(&mut writer)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        // A sibling hard link publishes the completed file without replacing a destination.
        fs::hard_link(&temp.0, destination)?;
        return Ok(report);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not reserve an output temporary file",
    ))
}

fn print_report(report: Report) {
    match report {
        Report::V1(stats) => println!(
            "original_bytes={} archive_bytes={} literal_blocks={} scope_blocks={}",
            stats.original_bytes, stats.archive_bytes, stats.literal_blocks, stats.scope_blocks
        ),
        Report::V2(stats) => println!(
            "original_bytes={} archive_bytes={} method=cm coded_frames={} stored_frames={} model_bytes={}",
            stats.original_bytes,
            stats.archive_bytes,
            stats.coded_frames,
            stats.stored_frames,
            stats.model_bytes
        ),
    }
}

fn sizes(report: &Report) -> (u64, u64) {
    match report {
        Report::V1(stats) => (stats.original_bytes, stats.archive_bytes),
        Report::V2(stats) => (stats.original_bytes, stats.archive_bytes),
    }
}

fn input(path: &Path) -> io::Result<BufReader<File>> {
    if !fs::metadata(path)?.is_file() {
        return Err(invalid("input must be a regular file"));
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("input must be a regular file"));
    }
    Ok(BufReader::new(file))
}

fn encode(path: &Path, output: impl Write, method: Method) -> io::Result<Report> {
    let source = input(path)?;
    match method {
        Method::Scope => compress(source, output).map(Report::V1),
        Method::ContextMixing(level) => {
            let options = cm::Options {
                level,
                input_bytes: Some(source.get_ref().metadata()?.len()),
                ..cm::Options::default()
            };
            cm::compress(source, output, options).map(Report::V2)
        }
    }
}

fn benchmark(directory: &Path, method: Method) -> io::Result<()> {
    let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    println!(
        "file\toriginal_bytes\tarchive_bytes\tencode_seconds\tdecode_seconds\t{}",
        match method {
            Method::Scope => "literal_blocks\tscope_blocks",
            Method::ContextMixing(_) => "stored_frames\tcoded_frames",
        }
    );
    for entry in entries {
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let archive_path = env::temp_dir().join(format!(
            ".soul-compress-benchmark-{}.soul",
            std::process::id()
        ));
        let start = Instant::now();
        let report = publish(&archive_path, |writer| encode(&path, writer, method))?;
        let archive = TemporaryFile(archive_path);
        let encode_time = start.elapsed();
        let (original_bytes, archive_bytes) = sizes(&report);
        let start = Instant::now();
        let decoded = decode(input(&archive.0)?, io::sink(), original_bytes)?;
        let decode_time = start.elapsed();
        if report != decoded {
            return Err(io::Error::other(
                "benchmark archive size accounting mismatch",
            ));
        }
        let (kept, modelled) = match report {
            Report::V1(stats) => (stats.literal_blocks, stats.scope_blocks),
            Report::V2(stats) => (stats.stored_frames, stats.coded_frames),
        };
        println!(
            "{:?}\t{original_bytes}\t{archive_bytes}\t{:.9}\t{:.9}\t{kept}\t{modelled}",
            entry.file_name(),
            encode_time.as_secs_f64(),
            decode_time.as_secs_f64(),
        );
    }
    Ok(())
}

fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let first = args.next().ok_or_else(|| invalid(USAGE))?;
    let command = first.to_str().ok_or_else(|| invalid("invalid command"))?;
    if matches!(command, "--help" | "-h" | "help") {
        println!("{USAGE}");
        return Ok(());
    }
    if command == "--version" {
        println!("soul-compress {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let path = PathBuf::from(args.next().ok_or_else(|| invalid(USAGE))?);
    let mut destination = None;
    let mut output_limit = None;
    let mut method = None;
    let mut level = None;
    while let Some(option) = args.next() {
        match option.to_str() {
            Some("-o" | "--output")
                if matches!(command, "compress" | "decompress") && destination.is_none() =>
            {
                destination = Some(PathBuf::from(
                    args.next().ok_or_else(|| invalid("missing output path"))?,
                ));
            }
            Some("--max-output")
                if matches!(command, "decompress" | "verify" | "inspect")
                    && output_limit.is_none() =>
            {
                output_limit = Some(
                    args.next()
                        .and_then(|value| value.to_str().and_then(|text| text.parse::<u64>().ok()))
                        .ok_or_else(|| invalid("--max-output requires a byte count"))?,
                );
            }
            Some("--method")
                if matches!(command, "compress" | "analyze" | "benchmark") && method.is_none() =>
            {
                method = match args.next().as_deref().and_then(|value| value.to_str()) {
                    Some("scope") => Some(Method::Scope),
                    Some("cm") => Some(Method::ContextMixing(cm::Options::default().level)),
                    _ => return Err(invalid("--method requires scope or cm")),
                };
            }
            Some("--level")
                if matches!(command, "compress" | "analyze" | "benchmark") && level.is_none() =>
            {
                level = Some(
                    args.next()
                        .and_then(|value| value.to_str().and_then(|text| text.parse::<u8>().ok()))
                        .filter(|value| (1..=cm::Options::MAX_LEVEL).contains(value))
                        .ok_or_else(|| invalid("--level requires a number from 1 through 4"))?,
                );
            }
            _ => return Err(invalid(USAGE)),
        }
    }
    let method = match (method, level) {
        (Some(Method::ContextMixing(_)), Some(level)) => Method::ContextMixing(level),
        (_, Some(_)) => return Err(invalid("--level applies only to --method cm")),
        (method, None) => method.unwrap_or(Method::Scope),
    };
    let limit = output_limit.unwrap_or(DEFAULT_LIMIT);
    match command {
        "compress" => {
            let destination = destination.unwrap_or_else(|| {
                let mut name: OsString = path.clone().into_os_string();
                name.push(".soul");
                PathBuf::from(name)
            });
            print_report(publish(&destination, |writer| {
                encode(&path, writer, method)
            })?);
        }
        "decompress" => {
            let destination = match destination {
                Some(destination) => destination,
                None if path.extension().is_some_and(|ext| ext == "soul") => {
                    let stripped = path.with_extension("");
                    if stripped.file_name().is_none() {
                        return Err(invalid("use -o to choose an output path"));
                    }
                    stripped
                }
                None => return Err(invalid("use -o when the archive has no .soul extension")),
            };
            print_report(publish(&destination, |writer| {
                decode(input(&path)?, writer, limit)
            })?);
        }
        "verify" | "inspect" => print_report(decode(input(&path)?, io::sink(), limit)?),
        "analyze" => print_report(encode(&path, io::sink(), method)?),
        "benchmark" => benchmark(&path, method)?,
        _ => return Err(invalid(USAGE)),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("soul-compress: {error}");
            ExitCode::FAILURE
        }
    }
}
