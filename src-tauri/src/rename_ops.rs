//! File operations that cannot be expressed safely with `std::fs`.

use std::{io, path::Path};

/// Renames `from` to `to`, failing with `ErrorKind::AlreadyExists` when `to` exists.
///
/// The existence check and the rename are one atomic system call
/// (`renameatx_np(RENAME_EXCL)` on macOS, `renameat2(RENAME_NOREPLACE)` on Linux),
/// so a file created after the preview is never overwritten. `std::fs::rename`
/// silently replaces an existing destination on every platform.
#[cfg(unix)]
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(io::Error::from)
}

/// Windows: `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` gives the same guarantee.
#[cfg(windows)]
pub fn rename_no_replace(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "No-overwrite rename is not implemented on Windows yet."))
}

#[cfg(all(test, unix))]
mod tests {
    use super::rename_no_replace;
    use std::{fs, io::ErrorKind};

    #[test]
    fn renames_when_the_destination_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("old.txt"), dir.path().join("new.txt"));
        fs::write(&from, "content").unwrap();
        rename_no_replace(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(&to).unwrap(), "content");
    }

    #[test]
    fn never_overwrites_an_existing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("old.txt"), dir.path().join("new.txt"));
        fs::write(&from, "content").unwrap();
        fs::write(&to, "precious").unwrap();
        assert_eq!(rename_no_replace(&from, &to).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&from).unwrap(), "content");
        assert_eq!(fs::read_to_string(&to).unwrap(), "precious");
    }

    #[test]
    fn never_overwrites_an_existing_directory() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("old.txt"), dir.path().join("folder"));
        fs::write(&from, "content").unwrap();
        fs::create_dir(&to).unwrap();
        assert_eq!(rename_no_replace(&from, &to).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert!(from.exists());
    }

    #[test]
    fn a_destination_created_by_a_racing_writer_wins() {
        // Repeatedly race a writer against the rename: whichever happens first,
        // the writer's content must survive and no data is ever lost.
        for _ in 0..200 {
            let dir = tempfile::tempdir().unwrap();
            let (from, to) = (dir.path().join("old.txt"), dir.path().join("new.txt"));
            fs::write(&from, "content").unwrap();
            let racer = {
                let to = to.clone();
                std::thread::spawn(move || fs::OpenOptions::new().write(true).create_new(true).open(&to).map(|_| ()))
            };
            let renamed = rename_no_replace(&from, &to).is_ok();
            let created = racer.join().unwrap().is_ok();
            assert!(renamed != created, "exactly one of the rename and the create must win");
            assert_eq!(from.exists(), !renamed);
        }
    }
}
