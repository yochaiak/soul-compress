#![forbid(unsafe_code)]

mod files;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Instant;

use files::{private_file, publish, store, Source};
use soul_compress::{cm, compress, decode_with_threads, fast, Report};

const DEFAULT_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
const MAX_THREADS: usize = 256;
const USAGE: &str = "Usage:
  soul-compress compress FILE [-o ARCHIVE] [METHOD] [--threads N]
  soul-compress decompress ARCHIVE [-o FILE] [--max-output BYTES] [--threads N]
  soul-compress verify ARCHIVE [--max-output BYTES] [--threads N]
  soul-compress inspect ARCHIVE [--max-output BYTES] [--threads N]
  soul-compress analyze FILE [METHOD] [--threads N]
  soul-compress benchmark FOLDER [METHOD] [--threads N]

METHOD:
  --method fast [--level 1-2]  The default, with level 1. Small archives. About 10 MB/s
                               for each core of an Apple M4 Pro, or 5 MB/s with level 2.
  --method cm [--level 1-4]    The smallest archives, at about 0.5 MB/s. Needs 70 to
                               250 MiB of memory for levels 1 to 4. Normally level 4.
  --method scope               Only for data of SOUL Engine. It does not make ordinary
                               files smaller.

The method fast uses all cores, or as many as --threads allows. Each one needs up to
45 MiB of memory, or 85 MiB with level 2. The number does not change the archive.
Restoring stops at 64 GiB unless --max-output sets another limit.

The archive format is experimental. Run verify before you delete an original.";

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

/// Archive a source, or fail if it changed while it was read.
fn encode(
    source: &Source,
    output: impl Write,
    method: Method,
    threads: usize,
) -> io::Result<Report> {
    let input = source.reader();
    let report = match method {
        Method::Scope => compress(input, output).map(Report::V1),
        Method::ContextMixing(level) => {
            let options = cm::Options {
                level,
                input_bytes: Some(source.bytes()),
                ..cm::Options::default()
            };
            cm::compress(input, output, options).map(Report::V2)
        }
        Method::Fast(level) => {
            let options = fast::Options {
                level,
                threads,
                ..fast::Options::default()
            };
            fast::compress(input, output, options).map(Report::V3)
        }
    }?;
    source.check_unchanged()?;
    Ok(report)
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
        let start = Instant::now();
        let source = Source::open(&entry.path())?;
        let (temporary, file) = private_file(&env::temp_dir())?;
        let report = store(&file, |writer| encode(&source, writer, method, threads))?;
        drop(file);
        let encode_time = start.elapsed();
        let (original_bytes, archive_bytes) = sizes(&report);
        let start = Instant::now();
        let archive = Source::open(&temporary.0)?;
        let decoded = decode_with_threads(archive.reader(), io::sink(), original_bytes, threads)?;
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
        (None | Some(Method::Fast(_)), Some(level @ 1..=fast::Options::MAX_LEVEL)) => {
            Method::Fast(level)
        }
        (_, Some(_)) => {
            let message = "--level is 1 or 2 with --method fast and 1 to 4 with --method cm";
            return Err(invalid(message));
        }
        (method, None) => method.unwrap_or(Method::Fast(fast::Options::default().level)),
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
            let source = Source::open(&path)?;
            let report = publish(&source, &destination, |writer| {
                encode(&source, writer, method, threads)
            })?;
            print_report(report);
            let (original_bytes, archive_bytes) = sizes(&report);
            if matches!(method, Method::Scope) && archive_bytes >= original_bytes {
                eprintln!("soul-compress: this method saved nothing; try --method fast");
            }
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
            let archive = Source::open(&path)?;
            print_report(publish(&archive, &destination, |writer| {
                decode_with_threads(archive.reader(), writer, limit, threads)
            })?);
        }
        "verify" | "inspect" => {
            let archive = Source::open(&path)?;
            print_report(decode_with_threads(
                archive.reader(),
                io::sink(),
                limit,
                threads,
            )?);
        }
        "analyze" => {
            let source = Source::open(&path)?;
            print_report(encode(&source, io::sink(), method, threads)?);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::time::{Duration, SystemTime};

    const CONTENT: &[u8] = b"the first state of a file that somebody writes to";
    const METHODS: [Method; 3] = [Method::Scope, Method::ContextMixing(1), Method::Fast(1)];

    /// Hands everything on, but does something else before the first write.
    struct Interrupted<W, F: FnOnce()> {
        output: W,
        interruption: Option<F>,
    }

    impl<W: Write, F: FnOnce()> Write for Interrupted<W, F> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if let Some(interruption) = self.interruption.take() {
                interruption();
            }
            self.output.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.output.flush()
        }
    }

    /// Archive a file with every method while something happens to it. Returns
    /// the results, and checks that a failure leaves nothing behind.
    fn archive_during(name: &str, event: impl Fn(&Path)) -> Vec<io::Result<Report>> {
        let folder = env::temp_dir().join(format!("soul-compress-{}-{name}", std::process::id()));
        let results = METHODS.map(|method| {
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir(&folder).unwrap();
            let path = folder.join("source");
            fs::write(&path, CONTENT).unwrap();

            let source = Source::open(&path).unwrap();
            let archive = folder.join("archive");
            let result = publish(&source, &archive, |output| {
                let interruption = Some(|| event(&path));
                let output = Interrupted {
                    output,
                    interruption,
                };
                encode(&source, output, method, 2)
            });
            assert_eq!(archive.exists(), result.is_ok(), "{name}");
            let _ = fs::remove_file(&archive);
            let _ = fs::remove_file(&path);
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "{name}");
            result
        });
        fs::remove_dir(&folder).unwrap();
        results.into()
    }

    fn writable(path: &Path) -> File {
        OpenOptions::new().write(true).open(path).unwrap()
    }

    #[test]
    fn a_source_that_stays_the_same_is_archived() {
        for result in archive_during("read", |path| assert_eq!(fs::read(path).unwrap(), CONTENT)) {
            assert_eq!(sizes(&result.unwrap()).0, CONTENT.len() as u64);
        }
    }

    #[test]
    fn a_source_that_changes_is_refused() {
        let date = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
        let later = SystemTime::now() + Duration::from_secs(10);
        let refused = |name: &str, event: &dyn Fn(&Path)| {
            for result in archive_during(name, event) {
                let message = result.expect_err(name).to_string();
                assert!(
                    message.contains("source changed while it was read"),
                    "{message}"
                );
            }
        };
        // Every change shows in one property alone.
        for (name, bytes) in [("shorter", 9), ("longer", 99)] {
            refused(name, &|path| {
                let before = date(path);
                let file = writable(path);
                file.set_len(bytes).unwrap();
                file.set_modified(before).unwrap();
            });
        }
        refused("same-size", &|path| {
            let mut file = writable(path);
            file.write_all(b"THE").unwrap();
            file.set_modified(later).unwrap();
        });
        refused("removed", &|path| fs::remove_file(path).unwrap());
        refused("replaced", &|path| {
            // Windows may give the new file the creation date of the old one.
            let date = if cfg!(unix) { date(path) } else { later };
            let other = path.with_extension("new");
            fs::write(&other, CONTENT.to_ascii_uppercase()).unwrap();
            writable(&other).set_modified(date).unwrap();
            fs::rename(&other, path).unwrap();
        });
    }
}
