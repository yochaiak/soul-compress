#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use soul_compress::{compress, decompress, verify, Stats};

const DEFAULT_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
const USAGE: &str = "Usage:
  soul-compress compress INPUT [-o ARCHIVE]
  soul-compress decompress ARCHIVE [-o OUTPUT] [--max-output BYTES]
  soul-compress verify ARCHIVE [--max-output BYTES]
  soul-compress inspect ARCHIVE [--max-output BYTES]
  soul-compress analyze INPUT
  soul-compress benchmark DIRECTORY";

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
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<Stats>,
) -> io::Result<Stats> {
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
        let stats = write(&mut writer)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        // A sibling hard link publishes the completed file without replacing a destination.
        fs::hard_link(&temp.0, destination)?;
        return Ok(stats);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not reserve an output temporary file",
    ))
}

fn print_stats(stats: Stats) {
    println!(
        "original_bytes={} archive_bytes={} literal_blocks={} scope_blocks={}",
        stats.original_bytes, stats.archive_bytes, stats.literal_blocks, stats.scope_blocks
    );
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

fn benchmark(directory: &Path) -> io::Result<()> {
    let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    println!("file\toriginal_bytes\tarchive_bytes\tencode_seconds\tdecode_seconds\tliteral_blocks\tscope_blocks");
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
        let stats = publish(&archive_path, |writer| compress(input(&path)?, writer))?;
        let archive = TemporaryFile(archive_path);
        let encode = start.elapsed();
        let start = Instant::now();
        let decoded = verify(input(&archive.0)?, stats.original_bytes)?;
        let decode = start.elapsed();
        if stats.original_bytes != decoded.original_bytes
            || stats.archive_bytes != decoded.archive_bytes
        {
            return Err(io::Error::other(
                "benchmark archive size accounting mismatch",
            ));
        }
        println!(
            "{:?}\t{}\t{}\t{:.9}\t{:.9}\t{}\t{}",
            entry.file_name(),
            stats.original_bytes,
            stats.archive_bytes,
            encode.as_secs_f64(),
            decode.as_secs_f64(),
            stats.literal_blocks,
            stats.scope_blocks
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
            _ => return Err(invalid(USAGE)),
        }
    }
    let limit = output_limit.unwrap_or(DEFAULT_LIMIT);
    match command {
        "compress" => {
            let destination = destination.unwrap_or_else(|| {
                let mut name: OsString = path.clone().into_os_string();
                name.push(".soul");
                PathBuf::from(name)
            });
            print_stats(publish(&destination, |writer| {
                compress(input(&path)?, writer)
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
            print_stats(publish(&destination, |writer| {
                decompress(input(&path)?, writer, limit)
            })?);
        }
        "verify" | "inspect" => print_stats(verify(input(&path)?, limit)?),
        "analyze" => print_stats(compress(input(&path)?, io::sink())?),
        "benchmark" => benchmark(&path)?,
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
