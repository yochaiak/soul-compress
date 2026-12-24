//! What the finished program does with files: who may read its output, and what
//! happens when a source changes while the program works.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const PROGRAM: &str = env!("CARGO_BIN_EXE_soul-compress");

/// A new folder that is removed at the end of its test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        Self::inside(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
    }

    fn inside(parent: &Path, name: &str) -> Self {
        let path = parent.join(format!("soul-compress-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// The unfinished output of a program that works in this folder.
    fn temporary_file(&self) -> Option<PathBuf> {
        let name = self.names().into_iter().find(|name| name.ends_with(".tmp"));
        name.map(|name| self.0.join(name))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run a program that finds no protection in the settings of the system: without
/// a umask, new files are open to everybody unless their creator says otherwise.
fn program<const N: usize>(arguments: [&OsStr; N]) -> Command {
    let mut command = if cfg!(unix) {
        let mut shell = Command::new("sh");
        shell.args(["-c", "umask 000; exec \"$0\" \"$@\"", PROGRAM]);
        shell
    } else {
        Command::new(PROGRAM)
    };
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn success(output: Output) -> String {
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{message}");
    message
}

/// Enough lines to keep the slow method busy while a test does something.
fn long_text() -> Vec<u8> {
    let mut text = Vec::new();
    for line in 0..20_000u32 {
        writeln!(text, "{line} {}", line.wrapping_mul(2_654_435_769)).unwrap();
    }
    text
}

#[test]
fn a_source_that_grows_during_the_work_leaves_no_archive() {
    let folder = Folder::new("grows");
    let source = folder.file("notes.txt", &long_text());
    let arguments = ["compress".as_ref(), source.as_ref(), "--method".as_ref()];
    let child = program(arguments).arg("cm").spawn().unwrap();
    let start = Instant::now();
    while folder.temporary_file().is_none() {
        assert!(start.elapsed() < Duration::from_secs(60));
        sleep(Duration::from_millis(1));
    }
    let mut writer = OpenOptions::new().append(true).open(&source).unwrap();
    writer.write_all(b"one more line\n").unwrap();
    drop(writer);

    let output = child.wait_with_output().unwrap();
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(
        message.contains("notes.txt changed while it was read"),
        "{message}"
    );
    assert_eq!(folder.names(), ["notes.txt"]);
}

#[test]
fn a_source_that_another_program_keeps_open_is_archived() {
    let folder = Folder::new("open");
    let source = folder.file("my notes.txt", b"nothing changes here");
    let writer = OpenOptions::new().append(true).open(&source).unwrap();
    let arguments = ["compress".as_ref(), source.as_ref(), "--method".as_ref()];
    success(program(arguments).arg("fast").output().unwrap());
    drop(writer);

    let [archive, restored] = ["my notes.txt.soul", "restored"].map(|name| folder.0.join(name));
    let arguments = ["decompress".as_ref(), archive.as_ref(), "-o".as_ref()];
    success(program(arguments).arg(&restored).output().unwrap());
    assert_eq!(fs::read(&restored).unwrap(), b"nothing changes here");
    let names = ["my notes.txt", "my notes.txt.soul", "restored"];
    assert_eq!(folder.names(), names);
}

#[test]
fn the_default_method_makes_ordinary_files_smaller() {
    let folder = Folder::new("default");
    let source = folder.file("notes.txt", &b"the same line again\n".repeat(99));
    let compress = |name: &str, options: &[&str]| {
        let archive = folder.0.join(name);
        let arguments = ["compress".as_ref(), source.as_ref(), "-o".as_ref()];
        let mut command = program(arguments);
        let message = success(command.arg(&archive).args(options).output().unwrap());
        (fs::read(&archive).unwrap(), message)
    };
    let original = fs::read(&source).unwrap();

    let (default, message) = compress("default.soul", &[]);
    assert!(
        default.len() < original.len() && message.is_empty(),
        "{message}"
    );
    assert_eq!(default, compress("fast.soul", &["--method", "fast"]).0);
    let second = compress("level-2.soul", &["--level", "2"]).0;
    assert_eq!(
        second,
        compress("fast-2.soul", &["--method", "fast", "--level", "2"]).0
    );

    // The method for data of SOUL Engine says that it is the wrong one here.
    let (scope, message) = compress("scope.soul", &["--method", "scope"]);
    assert!(scope.len() > original.len());
    assert!(message.contains("try --method fast"), "{message}");
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::fs::{File, Permissions};
    use std::os::unix::fs::{chown, symlink, MetadataExt, PermissionsExt};

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o7777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn convert(command: &str, input: &Path, output: &Path) -> String {
        let arguments = [command.as_ref(), input.as_ref(), "-o".as_ref()];
        let mut program = program(arguments);
        program.arg(output);
        if command == "compress" {
            program.args(["--method", "fast"]);
        }
        success(program.output().unwrap())
    }

    #[test]
    fn archives_and_restored_files_have_the_permissions_of_their_input() {
        let folder = Folder::new("modes");
        for wanted in [0o600, 0o400, 0o640, 0o644, 0o755, 0o4755, 0o2755, 0o1644] {
            let source = folder.file("source", b"content");
            let [archive, restored] = ["archive", "restored"].map(|name| folder.0.join(name));
            set_mode(&source, wanted);
            assert_eq!(convert("compress", &source, &archive), "");
            assert_eq!(mode(&archive), wanted & 0o777, "archive of {wanted:o}");
            assert_eq!(convert("decompress", &archive, &restored), "");
            assert_eq!(mode(&restored), wanted & 0o777, "restored {wanted:o}");
            assert_eq!(fs::read(&source).unwrap(), b"content");
            fs::remove_file(&restored).unwrap();

            // Nothing but the archive tells who may read the restored file.
            set_mode(&archive, 0o440);
            assert_eq!(convert("decompress", &archive, &restored), "");
            assert_eq!(mode(&restored), 0o440);
            for path in [source, archive, restored] {
                fs::remove_file(path).unwrap();
            }
        }
    }

    #[test]
    fn unfinished_files_are_private() {
        let folder = Folder::new("unfinished");
        let source = folder.file("source", &long_text());
        let [archive, restored] = ["archive", "restored"].map(|name| folder.0.join(name));
        set_mode(&source, 0o600);
        for (command, input, output) in [
            ("compress", &source, &archive),
            ("decompress", &archive, &restored),
        ] {
            let arguments = [command.as_ref(), input.as_ref(), "-o".as_ref()];
            let mut command = program(arguments);
            command.arg(output);
            if input == &source {
                command.args(["--method", "cm"]);
            }
            let mut child = command.spawn().unwrap();
            let mut looks = 0;
            while child.try_wait().unwrap().is_none() {
                // The file may get its final name between the search and the look.
                let unfinished = folder.temporary_file();
                if let Some(Ok(metadata)) = unfinished.map(fs::metadata) {
                    assert_eq!(metadata.mode() & 0o7777, 0o600);
                    looks += 1;
                }
                sleep(Duration::from_millis(1));
            }
            success(child.wait_with_output().unwrap());
            assert!(looks > 10, "only {looks} looks at the unfinished file");
            assert_eq!(mode(output), 0o600);
        }
        assert_eq!(folder.names(), ["archive", "restored", "source"]);
    }

    /// Archive a file for one group. Either its group may read the archive too,
    /// or no group may. Returns whether the archive has the same group.
    fn archive_for_a_group(source: &Path, folder: &Folder) -> bool {
        let archive = folder.0.join("archive");
        set_mode(source, 0o640);
        let message = convert("compress", source, &archive);
        let same_group =
            fs::metadata(source).unwrap().gid() == fs::metadata(&archive).unwrap().gid();
        assert_eq!(mode(&archive), if same_group { 0o640 } else { 0o600 });
        assert_eq!(message.contains("warning"), !same_group, "{message}");
        fs::remove_file(&archive).unwrap();

        // Where everybody may read the source, the group makes no difference.
        set_mode(source, 0o644);
        assert_eq!(convert("compress", source, &archive), "");
        assert_eq!(mode(&archive), 0o644);
        fs::remove_file(&archive).unwrap();
        same_group
    }

    #[test]
    fn no_other_group_gains_access() {
        let folder = Folder::new("groups");
        let source = folder.file("source", b"content");
        let usual = fs::metadata(&source).unwrap().gid();
        let groups = Command::new("id").arg("-G").output().unwrap().stdout;
        let groups = String::from_utf8(groups).unwrap();
        let mine: Vec<u32> = groups
            .split_whitespace()
            .map(|group| group.parse().unwrap())
            .collect();
        let other = mine
            .iter()
            .find(|&&group| group != usual && chown(&source, None, Some(group)).is_ok());
        match other {
            Some(group) => {
                assert_eq!(fs::metadata(&source).unwrap().gid(), *group);
                assert!(archive_for_a_group(&source, &folder));
                println!("The archive got the group {group} instead of {usual}.");
            }
            None => println!("Not tested: this user has no second group."),
        }

        // On macOS, files in /tmp get a group that usual accounts do not belong to.
        let elsewhere = Folder::inside(Path::new("/tmp"), "groups");
        let source = elsewhere.file("source", b"content");
        let group = fs::metadata(&source).unwrap().gid();
        let same = archive_for_a_group(&source, &folder);
        println!("Source with group {group} in /tmp: same group for the archive: {same}.");
    }

    #[test]
    fn links_and_the_standard_input_lead_to_the_real_file() {
        let folder = Folder::new("links");
        let source = folder.file("source", b"content");
        set_mode(&source, 0o600);
        let link = folder.0.join("link");
        symlink(&source, &link).unwrap();
        let direct = folder.0.join("direct");
        convert("compress", &source, &direct);
        for (name, input) in [("a", link.as_path()), ("b", Path::new("/dev/stdin"))] {
            let archive = folder.0.join(name);
            let arguments = ["compress".as_ref(), input.as_ref(), "-o".as_ref()];
            let mut command = program(arguments);
            command.arg(&archive).args(["--method", "fast"]);
            command.stdin(File::open(&source).unwrap());
            assert_eq!(success(command.output().unwrap()), "");
            assert_eq!(fs::read(&archive).unwrap(), fs::read(&direct).unwrap());
            assert_eq!(mode(&archive), 0o600);
        }
    }
}
