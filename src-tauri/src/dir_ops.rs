//! File operations relative to open directory handles.
//!
//! Every operation names a single entry inside an already open directory and
//! never follows symlinks, so a path cannot escape the selected folder, even if
//! a folder is swapped for a symlink while a batch runs. `std::fs` offers
//! neither directory-relative calls nor a rename that refuses to overwrite.

use rustix::fs::{
    AtFlags, CWD, Dir, FileType, Mode, OFlags, RenameFlags, Stat, Timespec, Timestamps, fstat,
    futimens, mkdirat, openat, renameat_with, statat, unlinkat,
};
use std::{
    fs::File,
    io,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryStat {
    pub kind: Kind,
    /// Device and inode: identifies the file across renames, unlike its path.
    pub identity: String,
    pub size: u64,
    pub modified_ms: i64,
}

/// Sent to the web view as a string: device numbers can exceed 2^53.
pub fn identity(dev: u64, ino: u64) -> String {
    format!("{dev}:{ino}")
}

pub fn modified_ms(seconds: i64, nanoseconds: i64) -> i64 {
    seconds * 1000 + nanoseconds.div_euclid(1_000_000)
}

fn kind_of(file_type: FileType) -> Kind {
    match file_type {
        FileType::RegularFile => Kind::File,
        FileType::Directory => Kind::Directory,
        _ => Kind::Other,
    }
}

fn entry_stat(stat: &Stat) -> EntryStat {
    EntryStat {
        kind: kind_of(FileType::from_raw_mode(stat.st_mode as _)),
        #[allow(clippy::unnecessary_cast)]
        identity: identity(stat.st_dev as u64, stat.st_ino as u64),
        size: stat.st_size as u64,
        modified_ms: modified_ms(stat.st_mtime, stat.st_mtime_nsec),
    }
}

/// Opens the selected folder itself. Its path was canonicalized when it was picked.
pub fn open_root(path: &Path) -> io::Result<OwnedFd> {
    Ok(openat(
        CWD,
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

/// Opens a subfolder; fails for symlinks and anything that is not a folder.
pub fn open_dir(dir: BorrowedFd, name: &str) -> io::Result<OwnedFd> {
    Ok(openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

/// Describes an entry without following symlinks. Missing entries are `None`.
pub fn stat_at(dir: BorrowedFd, name: &str) -> io::Result<Option<EntryStat>> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => Ok(Some(entry_stat(&stat))),
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Lists entry names and kinds. Names that are not UTF-8 are reported lossily;
/// they can never match a validated path, so they only take part in collision checks.
pub fn list(dir: BorrowedFd) -> io::Result<Vec<(String, Kind)>> {
    let mut entries = Vec::new();
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "." || name == ".." {
            continue;
        }
        let kind = match entry.file_type() {
            FileType::Unknown => stat_at(dir, &name)?.map_or(Kind::Other, |stat| stat.kind),
            file_type => kind_of(file_type),
        };
        entries.push((name, kind));
    }
    Ok(entries)
}

pub fn make_dir(dir: BorrowedFd, name: &str) -> io::Result<()> {
    Ok(mkdirat(dir, name, Mode::from_raw_mode(0o777))?)
}

/// Renames an entry, failing with `ErrorKind::AlreadyExists` when the destination exists.
///
/// The existence check and the rename are one atomic system call
/// (`renameatx_np(RENAME_EXCL)` on macOS, `renameat2(RENAME_NOREPLACE)` on Linux),
/// so a file created after the preview is never overwritten.
pub fn rename_no_replace(
    from_dir: BorrowedFd,
    from: &str,
    to_dir: BorrowedFd,
    to: &str,
) -> io::Result<()> {
    Ok(renameat_with(
        from_dir,
        from,
        to_dir,
        to,
        RenameFlags::NOREPLACE,
    )?)
}

pub fn remove_file(dir: BorrowedFd, name: &str) -> io::Result<()> {
    Ok(unlinkat(dir, name, AtFlags::empty())?)
}

/// Removes a folder only if it is empty.
pub fn remove_empty_dir(dir: BorrowedFd, name: &str) -> io::Result<()> {
    Ok(unlinkat(dir, name, AtFlags::REMOVEDIR)?)
}

/// Copies a file to a new destination, failing with `ErrorKind::AlreadyExists`
/// when it exists. Keeps the modification date and permissions. On APFS the
/// copy is an instant clone that shares storage with the source.
pub fn copy_exclusive(
    from_dir: BorrowedFd,
    from: &str,
    to_dir: BorrowedFd,
    to: &str,
) -> io::Result<()> {
    let source = openat(
        from_dir,
        from,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    #[cfg(target_os = "macos")]
    match rustix::fs::fclonefileat(&source, to_dir, to, rustix::fs::CloneFlags::NOFOLLOW) {
        Ok(()) => return Ok(()),
        Err(rustix::io::Errno::EXIST) => return Err(rustix::io::Errno::EXIST.into()),
        // Not APFS, or cloning is unsupported here: fall back to copying the data.
        Err(_) => {}
    }
    let stat = fstat(&source)?;
    let destination = openat(
        to_dir,
        to,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?;
    let copied = (|| {
        let mut writer = File::from(destination);
        io::copy(&mut File::from(source), &mut writer)?;
        rustix::fs::fchmod(
            writer.as_fd(),
            Mode::from_raw_mode(stat.st_mode as _) & Mode::from_raw_mode(0o7777),
        )?;
        let time = |seconds, nanoseconds| Timespec {
            tv_sec: seconds as _,
            tv_nsec: nanoseconds as _,
        };
        futimens(
            writer.as_fd(),
            &Timestamps {
                last_access: time(stat.st_atime, stat.st_atime_nsec),
                last_modification: time(stat.st_mtime, stat.st_mtime_nsec),
            },
        )?;
        // The source may be deleted next; make sure the copy is on disk first.
        writer.sync_all()
    })();
    if copied.is_err() {
        // This call created the destination exclusively, so it is ours to remove.
        let _ = remove_file(to_dir, to);
    }
    copied
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::ErrorKind, os::fd::AsFd};

    fn root() -> (tempfile::TempDir, OwnedFd) {
        let dir = tempfile::tempdir().unwrap();
        let fd = open_root(dir.path()).unwrap();
        (dir, fd)
    }

    #[test]
    fn renames_when_the_destination_is_free() {
        let (dir, fd) = root();
        fs::write(dir.path().join("old.txt"), "content").unwrap();
        rename_no_replace(fd.as_fd(), "old.txt", fd.as_fd(), "new.txt").unwrap();
        assert!(!dir.path().join("old.txt").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("new.txt")).unwrap(),
            "content"
        );
    }

    #[test]
    fn never_overwrites_an_existing_file_or_folder() {
        let (dir, fd) = root();
        fs::write(dir.path().join("old.txt"), "content").unwrap();
        fs::write(dir.path().join("new.txt"), "precious").unwrap();
        fs::create_dir(dir.path().join("folder")).unwrap();
        for target in ["new.txt", "folder"] {
            let error = rename_no_replace(fd.as_fd(), "old.txt", fd.as_fd(), target).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("new.txt")).unwrap(),
            "precious"
        );
        assert!(dir.path().join("old.txt").exists());
    }

    #[test]
    fn a_destination_created_by_a_racing_writer_wins() {
        // Whichever of the rename and the create happens first, nothing is lost.
        for _ in 0..200 {
            let (dir, fd) = root();
            fs::write(dir.path().join("old.txt"), "content").unwrap();
            let to = dir.path().join("new.txt");
            let racer = std::thread::spawn(move || {
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&to)
                    .map(|_| ())
            });
            let renamed = rename_no_replace(fd.as_fd(), "old.txt", fd.as_fd(), "new.txt").is_ok();
            let created = racer.join().unwrap().is_ok();
            assert!(
                renamed != created,
                "exactly one of the rename and the create must win"
            );
            assert_eq!(dir.path().join("old.txt").exists(), !renamed);
        }
    }

    #[test]
    fn does_not_traverse_symlinked_folders() {
        let (dir, fd) = root();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        assert!(open_dir(fd.as_fd(), "link").is_err());
        assert_eq!(
            stat_at(fd.as_fd(), "link").unwrap().unwrap().kind,
            Kind::Other
        );
        assert_eq!(
            list(fd.as_fd()).unwrap(),
            vec![("link".to_owned(), Kind::Other)]
        );
    }

    #[test]
    fn copies_exclusively_and_keeps_the_modification_date() {
        let (dir, fd) = root();
        let source = dir.path().join("old.txt");
        fs::write(&source, "content").unwrap();
        let modified =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        copy_exclusive(fd.as_fd(), "old.txt", fd.as_fd(), "new.txt").unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("new.txt")).unwrap(),
            "content"
        );
        assert_eq!(
            fs::metadata(dir.path().join("new.txt"))
                .unwrap()
                .modified()
                .unwrap(),
            modified
        );
        let error = copy_exclusive(fd.as_fd(), "old.txt", fd.as_fd(), "new.txt").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    }

    #[test]
    fn reports_missing_entries_as_none() {
        let (_dir, fd) = root();
        assert_eq!(stat_at(fd.as_fd(), "missing.txt").unwrap(), None);
    }
}
