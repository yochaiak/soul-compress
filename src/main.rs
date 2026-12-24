#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Instant;

use soul_compress::{cm, compress, decode_with_threads, fast, Report};

const DEFAULT_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
const MAX_THREADS: usize = 256;
const USAGE: &str = "Usage:
  soul-compress compress INPUT [-o ARCHIVE] [METHOD] [--threads N]
  soul-compress decompress ARCHIVE [-o OUTPUT] [--max-output BYTES] [--threads N]
  soul-compress verify ARCHIVE [--max-output BYTES] [--threads N]
  soul-compress inspect ARCHIVE [--max-output BYTES] [--threads N]
  soul-compress analyze INPUT [METHOD] [--threads N]
  soul-compress benchmark DIRECTORY [METHOD] [--threads N]

METHOD:
  --method scope               version 1 archive with Scope and literal blocks (default)
  --method cm [--level 1-4]    version 2 archive with an online-learned context-mixing
                               model; about 0.5 MB/s, with 70 to 250 MiB of memory for
                               levels 1 to 4 (default 4)
  --method fast [--level 1-2]  version 3 archive with a fast learned model; about 10 MB/s
                               for each thread on an Apple M4 Pro, or 5 MB/s with level 2
                               (default 1)

Version 3 archives use all processor cores, or as many threads as --threads allows. Each
thread needs up to 45 MiB, or 85 MiB with level 2. The number of threads does not change
the archive.";

#[derive(Clone, Copy)]
enum Method {
    Scope,
    ContextMixing(u8),
    Fast(u8),
}

/// One thread for every core that this process may use.
fn all_cores() -> usize {
    thread::available_parallelism().map_or(1, |count| count.get())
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
        Report::V3(stats) => println!(
            "original_bytes={} archive_bytes={} method=fast coded_frames={} stored_frames={} model_bytes={}",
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
        Report::V3(stats) => (stats.original_bytes, stats.archive_bytes),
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

fn encode(path: &Path, output: impl Write, method: Method, threads: usize) -> io::Result<Report> {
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
        Method::Fast(level) => {
            let options = fast::Options {
                level,
                threads,
                ..fast::Options::default()
            };
            fast::compress(source, output, options).map(Report::V3)
        }
    }
}

fn benchmark(directory: &Path, method: Method, threads: usize) -> io::Result<()> {
    let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    println!(
        "file\toriginal_bytes\tarchive_bytes\tencode_seconds\tdecode_seconds\t{}",
        match method {
            Method::Scope => "literal_blocks\tscope_blocks",
            Method::ContextMixing(_) | Method::Fast(_) => "stored_frames\tcoded_frames",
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
        let report = publish(&archive_path, |writer| {
            encode(&path, writer, method, threads)
        })?;
        let archive = TemporaryFile(archive_path);
        let encode_time = start.elapsed();
        let (original_bytes, archive_bytes) = sizes(&report);
        let start = Instant::now();
        let decoded = decode_with_threads(input(&archive.0)?, io::sink(), original_bytes, threads)?;
        let decode_time = start.elapsed();
        if report != decoded {
            return Err(io::Error::other(
                "benchmark archive size accounting mismatch",
            ));
        }
        let (kept, modelled) = match report {
            Report::V1(stats) => (stats.literal_blocks, stats.scope_blocks),
            Report::V2(stats) => (stats.stored_frames, stats.coded_frames),
            Report::V3(stats) => (stats.stored_frames, stats.coded_frames),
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
    let mut threads = None;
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
                    Some("fast") => Some(Method::Fast(fast::Options::default().level)),
                    _ => return Err(invalid("--method requires scope, cm or fast")),
                };
            }
            Some("--level")
                if matches!(command, "compress" | "analyze" | "benchmark") && level.is_none() =>
            {
                level = Some(
                    args.next()
                        .and_then(|value| value.to_str().and_then(|text| text.parse::<u8>().ok()))
                        .ok_or_else(|| invalid("--level requires a number"))?,
                );
            }
            Some("--threads") if threads.is_none() => {
                threads = Some(
                    args.next()
                        .and_then(|value| value.to_str().and_then(|text| text.parse().ok()))
                        .filter(|threads| (1..=MAX_THREADS).contains(threads))
                        .ok_or_else(|| invalid("--threads requires a number from 1 through 256"))?,
                );
            }
            _ => return Err(invalid(USAGE)),
        }
    }
    let method = match (method, level) {
        (Some(Method::ContextMixing(_)), Some(level @ 1..=cm::Options::MAX_LEVEL)) => {
            Method::ContextMixing(level)
        }
        (Some(Method::Fast(_)), Some(level @ 1..=fast::Options::MAX_LEVEL)) => Method::Fast(level),
        (_, Some(_)) => {
            let message = "--level is 1 to 4 with --method cm and 1 or 2 with --method fast";
            return Err(invalid(message));
        }
        (method, None) => method.unwrap_or(Method::Scope),
    };
    let threads = threads.unwrap_or_else(all_cores);
    let limit = output_limit.unwrap_or(DEFAULT_LIMIT);
    match command {
        "compress" => {
            let destination = destination.unwrap_or_else(|| {
                let mut name: OsString = path.clone().into_os_string();
                name.push(".soul");
                PathBuf::from(name)
            });
            print_report(publish(&destination, |writer| {
                encode(&path, writer, method, threads)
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
                decode_with_threads(input(&path)?, writer, limit, threads)
            })?);
        }
        "verify" | "inspect" => {
            print_report(decode_with_threads(
                input(&path)?,
                io::sink(),
                limit,
                threads,
            )?);
        }
        "analyze" => print_report(encode(&path, io::sink(), method, threads)?),
        "benchmark" => benchmark(&path, method, threads)?,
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
