//! Input files that must not change while they are read, and output files that
//! appear complete or not at all, with the permissions of their input.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::time::SystemTime;

#[cfg(unix)]
use std::os::unix::fs::{fchown, MetadataExt, OpenOptionsExt, PermissionsExt};

/// An open regular file, with the state that its path led to beforehand.
pub struct Source {
    path: PathBuf,
    file: File,
    state: State,
}

/// Two equal states of a path mean the same file with the same content, unless
/// somebody restored the size and the date after a change.
#[derive(PartialEq)]
struct State {
    bytes: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
    /// Stable Rust has no file identity for Windows.
    #[cfg(not(unix))]
    created: Option<SystemTime>,
}

impl State {
    fn of(metadata: &Metadata) -> Self {
        Self {
            bytes: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
            #[cfg(not(unix))]
            created: metadata.created().ok(),
        }
    }
}

impl Source {
    pub fn open(path: &Path) -> io::Result<Self> {
        let not_a_file =
            || io::Error::new(io::ErrorKind::InvalidInput, "input must be a regular file");
        // Before opening, because a named pipe would wait for its writer.
        let metadata = fs::metadata(path)?;
        if !metadata.is_file() {
            return Err(not_a_file());
        }
        let file = File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(not_a_file());
        }
        Ok(Self {
            path: path.to_owned(),
            file,
            state: State::of(&metadata),
        })
    }

    pub fn bytes(&self) -> u64 {
        self.state.bytes
    }

    pub fn reader(&self) -> BufReader<&File> {
        BufReader::new(&self.file)
    }

    /// Fail unless the path still leads to the same file with the same size and date.
    pub fn check_unchanged(&self) -> io::Result<()> {
        match fs::metadata(&self.path) {
            Ok(metadata) if State::of(&metadata) == self.state => Ok(()),
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Err(io::Error::other(format!(
                "{} changed while it was read; try again when nothing else writes to it",
                self.path.display()
            ))),
        }
    }
}

/// A file that disappears again.
pub struct TemporaryFile(pub PathBuf);

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Create a file that only its owner may read, from the first moment on.
pub fn private_file(directory: &Path) -> io::Result<(TemporaryFile, File)> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    for attempt in 0..100 {
        let path = directory.join(format!(".soul-compress-{}-{attempt}.tmp", process::id()));
        match options.open(&path) {
            Ok(file) => return Ok((TemporaryFile(path), file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not reserve an output temporary file",
    ))
}

/// Write a file through a buffer and wait until the system has stored it.
pub fn store<T>(
    file: &File,
    write: impl FnOnce(&mut BufWriter<&File>) -> io::Result<T>,
) -> io::Result<T> {
    let mut writer = BufWriter::new(file);
    let result = write(&mut writer)?;
    writer.flush()?;
    file.sync_all()?;
    Ok(result)
}

/// Write a new file beside the destination and give it its permissions and its
/// name when it is complete. An existing destination stays as it is.
pub fn publish<T>(
    source: &Source,
    destination: &Path,
    write: impl FnOnce(&mut BufWriter<&File>) -> io::Result<T>,
) -> io::Result<T> {
    if destination.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "output already exists",
        ));
    }
    let directory = destination.parent().unwrap_or_else(|| Path::new("."));
    let (temporary, file) = private_file(directory)?;
    check_links(&temporary.0)?;
    let result = store(&file, write)?;
    if let Err(error) = copy_permissions(&source.file, &file) {
        eprintln!(
            "soul-compress: warning: {} did not get all permissions of the input: {error}",
            destination.display()
        );
    }
    drop(file);
    // A sibling hard link publishes the completed file without replacing a destination.
    fs::hard_link(&temporary.0, destination)?;
    Ok(result)
}

/// Fail before the work, not after it, if the disk cannot publish the result.
fn check_links(temporary: &Path) -> io::Result<()> {
    let link = temporary.with_extension("link.tmp");
    match fs::hard_link(temporary, &link) {
        Ok(()) => fs::remove_file(&link),
        // Left over from an interrupted run. The disk has links then.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!(
                "the output needs a disk with hard links, which FAT and exFAT do not have; \
                 choose another one with -o ({error})"
            ),
        )),
    }
}

/// Give a file of ours the group and the permissions of another one.
#[cfg(unix)]
fn copy_permissions(from: &File, to: &File) -> io::Result<()> {
    let wanted = from.metadata()?;
    // The system refuses a group that we are not a member of. What counts is the result.
    let _ = fchown(to, None, Some(wanted.gid()));
    let same_group = to.metadata()?.gid() == wanted.gid();
    let mode = permitted(wanted.mode(), same_group);
    to.set_permissions(fs::Permissions::from_mode(mode))?;
    if mode != wanted.mode() & 0o777 {
        return Err(io::Error::other("its group could not be set"));
    }
    Ok(())
}

/// On Windows, a new file has the access rights of its folder.
#[cfg(not(unix))]
fn copy_permissions(_: &File, _: &File) -> io::Result<()> {
    Ok(())
}

/// The permissions for a file with the same content, without setuid, setgid and
/// sticky bits. In another group, a right remains only if both the group and
/// all others had it, so that nobody gains one.
#[cfg(unix)]
fn permitted(mode: u32, same_group: bool) -> u32 {
    if same_group {
        return mode & 0o777;
    }
    let both = (mode >> 3) & mode & 0o7;
    (mode & 0o700) | (both << 3) | both
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_without_links_is_named_before_the_work() {
        let (temporary, _) = private_file(&std::env::temp_dir()).unwrap();
        let link = temporary.0.with_extension("link.tmp");
        check_links(&temporary.0).unwrap();
        assert!(temporary.0.exists() && !link.exists());

        // A file of somebody else stays.
        fs::write(&link, b"left over").unwrap();
        check_links(&temporary.0).unwrap();
        assert_eq!(fs::read(&link).unwrap(), b"left over");
        fs::remove_file(&link).unwrap();

        // No link can be made to a file that is gone, as on a disk without links.
        fs::remove_file(&temporary.0).unwrap();
        let message = check_links(&temporary.0).unwrap_err().to_string();
        assert!(
            message.contains("needs a disk with hard links"),
            "{message}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn no_permission_is_added_and_no_special_bit_is_kept() {
        for mode in 0..0o10000 {
            assert_eq!(permitted(mode, true), mode & 0o777);
            // Somebody in the new group may have been in the old group or not.
            let elsewhere = permitted(mode, false);
            assert_eq!(elsewhere & 0o700, mode & 0o700);
            for reader in [elsewhere >> 3 & 7, elsewhere & 7] {
                assert_eq!(reader, mode >> 3 & mode & 7, "{mode:o}");
            }
            assert_eq!(elsewhere & !0o777, 0);
        }
        assert_eq!(permitted(0o104755, true), 0o755);
        assert_eq!(permitted(0o100640, false), 0o600);
        assert_eq!(permitted(0o100644, false), 0o644);
    }
}
