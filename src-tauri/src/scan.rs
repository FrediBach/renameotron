//! Folder scanning: a complete snapshot, never a silently truncated listing.

use crate::{
    dir_ops::{identity, modified_ms},
    image_metadata::{self, ImageMetadata},
};
use rayon::prelude::*;
use serde::Serialize;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const MAX_FILES: usize = 10_000;
const MAX_ENTRIES: usize = 20_000;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScannedFile {
    /// Relative to the selected folder, with forward slashes.
    pub path: String,
    pub name: String,
    pub size: u64,
    /// MIME type guessed from the extension, like browsers do. Empty when unknown.
    #[serde(rename = "type")]
    pub mime: String,
    pub last_modified: i64,
    pub metadata: ImageMetadata,
    pub identity: String,
}

struct Found {
    absolute: PathBuf,
    path: String,
    name: String,
    metadata: fs::Metadata,
}

fn thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn visit(
    directory: &Path,
    prefix: &str,
    depth: usize,
    recursive: bool,
    entries: &mut usize,
    found: &mut Vec<Found>,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "Folders deeper than {MAX_DEPTH} levels are not supported in this preview."
        ));
    }
    let listing = fs::read_dir(directory).map_err(|error| {
        format!(
            "Could not read {}: {error}",
            if prefix.is_empty() {
                "the folder"
            } else {
                prefix
            }
        )
    })?;
    for entry in listing {
        let entry = entry.map_err(|error| format!("Could not read the folder: {error}"))?;
        *entries += 1;
        if *entries > MAX_ENTRIES {
            return Err(format!(
                "This folder exceeds the {} entry preview limit. Choose a smaller folder.",
                thousands(MAX_ENTRIES)
            ));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| format!("Unsupported file name: {}", name.to_string_lossy()))?;
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        // Neither call follows symlinks: links and special files are skipped.
        let file_type = entry
            .file_type()
            .map_err(|error| format!("Could not read {path}: {error}"))?;
        if file_type.is_dir() {
            if recursive {
                visit(&entry.path(), &path, depth + 1, recursive, entries, found)?;
            }
        } else if file_type.is_file() {
            if found.len() >= MAX_FILES {
                return Err(format!(
                    "This folder exceeds the {} file preview limit. Choose a smaller folder.",
                    thousands(MAX_FILES)
                ));
            }
            let metadata = entry
                .metadata()
                .map_err(|error| format!("Could not read {path}: {error}"))?;
            found.push(Found {
                absolute: entry.path(),
                path,
                name,
                metadata,
            });
        }
    }
    Ok(())
}

/// Lists files and reads their metadata in parallel. No files are modified.
pub fn scan(
    root: &Path,
    recursive: bool,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Vec<ScannedFile>, String> {
    let mut found = Vec::new();
    visit(root, "", 0, recursive, &mut 0, &mut found)?;
    let total = found.len();
    progress(0, total);
    let done = AtomicUsize::new(0);
    let files = found
        .into_par_iter()
        .map(|file| {
            let metadata = image_metadata::read(&file.absolute);
            let completed = done.fetch_add(1, Ordering::Relaxed) + 1;
            if completed.is_multiple_of(100) || completed == total {
                progress(completed, total);
            }
            ScannedFile {
                mime: mime_guess::from_path(&file.name)
                    .first_raw()
                    .unwrap_or_default()
                    .to_owned(),
                size: file.metadata.size(),
                last_modified: modified_ms(file.metadata.mtime(), file.metadata.mtime_nsec()),
                identity: identity(file.metadata.dev(), file.metadata.ino()),
                path: file.path,
                name: file.name,
                metadata,
            }
        })
        .collect();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(files: &[ScannedFile]) -> Vec<&str> {
        let mut paths: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
        paths.sort();
        paths
    }

    #[test]
    fn respects_recursive_scanning_and_returns_relative_paths() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        fs::create_dir_all(dir.path().join("nested/deeper")).unwrap();
        fs::write(dir.path().join("nested/deeper/b.JPG"), "b").unwrap();
        assert_eq!(
            paths(&scan(dir.path(), false, &|_, _| {}).unwrap()),
            ["a.txt"]
        );
        let files = scan(dir.path(), true, &|_, _| {}).unwrap();
        assert_eq!(paths(&files), ["a.txt", "nested/deeper/b.JPG"]);
        let image = files.iter().find(|file| file.name == "b.JPG").unwrap();
        assert_eq!((image.size, image.mime.as_str()), (1, "image/jpeg"));
    }

    #[test]
    fn skips_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), "x").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("linked-folder")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            dir.path().join("linked-file.txt"),
        )
        .unwrap();
        assert!(scan(dir.path(), true, &|_, _| {}).unwrap().is_empty());
    }

    #[test]
    fn refuses_to_truncate_large_folders() {
        let dir = tempfile::tempdir().unwrap();
        let mut nested = dir.path().to_path_buf();
        for _ in 0..=MAX_DEPTH {
            nested.push("d");
        }
        fs::create_dir_all(&nested).unwrap();
        assert!(
            scan(dir.path(), true, &|_, _| {})
                .unwrap_err()
                .contains("deeper than 32")
        );
        assert!(scan(dir.path(), false, &|_, _| {}).is_ok());
    }

    #[test]
    fn reports_progress_up_to_the_total() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..150 {
            fs::write(dir.path().join(format!("{index}.txt")), "").unwrap();
        }
        let last = std::sync::Mutex::new((0, 0));
        scan(dir.path(), false, &|done, total| {
            let mut last = last.lock().unwrap();
            *last = (last.0.max(done), total);
        })
        .unwrap();
        assert_eq!(*last.lock().unwrap(), (150, 150));
    }

    #[test]
    fn formats_limits_like_the_web_build() {
        assert_eq!(thousands(20_000), "20,000");
        assert_eq!(thousands(999), "999");
    }
}
