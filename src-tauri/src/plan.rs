//! Applies a rename plan, mirroring applyRenamePlan in src/lib/platform/browser.ts.
//!
//! The whole plan is checked before anything changes, and the batch stops at the
//! first failure. Unlike the browser, renames and copies refuse to overwrite in
//! the same atomic system call, so a destination created after the checks is
//! never replaced.

use crate::{
    dir_ops::{self, Kind},
    paths,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io,
    os::fd::{AsFd, OwnedFd},
    path::Path,
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Native,
    Copy,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRow {
    pub source: String,
    pub target: String,
    /// The scan's identity, size, and modification time: the file must be unchanged.
    pub identity: String,
    pub size: u64,
    pub last_modified: i64,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameResult {
    pub source: String,
    pub destination: String,
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Folders this operation created, so an undo can remove them again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub created_folders: Vec<String>,
}

const COPY_REMAINS: &str =
    " A verified copy remains at the destination; the source was not intentionally removed.";
const SOURCE_KEPT: &str = " The source was not removed.";

/// Directory listings keyed by relative folder path, then by `paths::key` of each name.
type ListingCache = HashMap<String, HashMap<String, (String, Kind)>>;

fn describe(error: io::Error) -> String {
    let text = error.to_string();
    match text.find(" (os error") {
        Some(index) => format!("{}.", &text[..index]),
        None => text,
    }
}

fn exists_message(target: &str) -> String {
    format!(
        "Destination already exists: {target}. Existing entries are never intentionally overwritten."
    )
}

fn listing(dir: &OwnedFd) -> Result<HashMap<String, (String, Kind)>, String> {
    let mut entries = HashMap::new();
    for (name, kind) in dir_ops::list(dir.as_fd()).map_err(describe)? {
        if entries
            .insert(paths::key(&name), (name.clone(), kind))
            .is_some()
        {
            return Err(format!(
                "The folder contains ambiguous names differing only by case or Unicode normalization: {name}"
            ));
        }
    }
    Ok(entries)
}

/// Finds an entry by name, ignoring case and Unicode normalization.
fn lookup(
    dir: &OwnedFd,
    dir_path: &str,
    name: &str,
    cache: &mut Option<&mut ListingCache>,
) -> Result<Option<(String, Kind)>, String> {
    let key = paths::key(name);
    match cache {
        Some(cache) => {
            if !cache.contains_key(dir_path) {
                cache.insert(dir_path.to_owned(), listing(dir)?);
            }
            Ok(cache[dir_path].get(&key).cloned())
        }
        None => Ok(listing(dir)?.remove(&key)),
    }
}

struct Source {
    parent: OwnedFd,
    name: String,
}

/// The source must still be the scanned file, unmodified.
fn current_source(root: &OwnedFd, row: &PlanRow) -> Result<Source, String> {
    let parts = paths::split(&row.source, false)?;
    let (name, folders) = parts
        .split_last()
        .expect("split returns at least one segment");
    let missing = || {
        format!(
            "Source no longer exists: {}. Refresh the folder.",
            row.source
        )
    };
    let mut parent = root.try_clone().map_err(describe)?;
    for folder in folders {
        parent = dir_ops::open_dir(parent.as_fd(), folder).map_err(|_| missing())?;
    }
    let stat = dir_ops::stat_at(parent.as_fd(), name)
        .map_err(describe)?
        .ok_or_else(missing)?;
    if stat.kind != Kind::File || stat.identity != row.identity {
        return Err(format!(
            "Source was replaced since preview: {}. Refresh the folder.",
            row.source
        ));
    }
    if stat.size != row.size || stat.modified_ms != row.last_modified {
        return Err(format!(
            "Source changed since preview: {}. Refresh the folder.",
            row.source
        ));
    }
    Ok(Source {
        parent,
        name: (*name).to_owned(),
    })
}

/// Checks the complete destination path, including case-insensitive collisions.
/// Returns `None` when a folder is missing and `create` is false.
fn destination_parent(
    root: &OwnedFd,
    parts: &[&str],
    create: bool,
    mut cache: Option<&mut ListingCache>,
    created: &mut Vec<String>,
) -> Result<Option<OwnedFd>, String> {
    let (leaf, folders) = parts
        .split_last()
        .expect("split returns at least one segment");
    let mut dir = root.try_clone().map_err(describe)?;
    let mut dir_path = String::new();
    for part in folders {
        match lookup(&dir, &dir_path, part, &mut cache)? {
            Some((_, kind)) if kind != Kind::Directory => {
                return Err(format!("A file blocks the destination folder: {part}"));
            }
            Some((name, _)) if name != *part => {
                return Err(format!(
                    "Folder name differs by case or Unicode normalization: {part}"
                ));
            }
            Some(_) => {}
            None if !create => return Ok(None),
            None => match dir_ops::make_dir(dir.as_fd(), part) {
                // Another process may have created it meanwhile; opening it checks it is a real folder.
                Ok(()) => created.push(if dir_path.is_empty() {
                    (*part).to_owned()
                } else {
                    format!("{dir_path}/{part}")
                }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(describe(error)),
            },
        }
        dir = dir_ops::open_dir(dir.as_fd(), part)
            .map_err(|_| format!("A file blocks the destination folder: {part}"))?;
        dir_path = if dir_path.is_empty() {
            (*part).to_owned()
        } else {
            format!("{dir_path}/{part}")
        };
    }
    if lookup(&dir, &dir_path, leaf, &mut cache)?.is_some() {
        return Err(exists_message(&parts.join("/")));
    }
    Ok(Some(dir))
}

fn preflight(root: &OwnedFd, rows: &[PlanRow]) -> Result<(), (usize, String)> {
    let mut targets = HashSet::new();
    let mut sources = HashSet::new();
    let mut planned_folders = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        let fail = |error: String| (index, error);
        let parts = paths::split(&row.target, true).map_err(fail)?;
        let target = paths::key(&row.target);
        if !targets.insert(target.clone()) {
            return Err(fail(format!(
                "Multiple files have the same destination: {}",
                row.target
            )));
        }
        let source = paths::key(&row.source);
        if !sources.insert(source.clone()) {
            return Err(fail(format!(
                "The source appears more than once: {}",
                row.source
            )));
        }
        if target == source {
            return Err(fail(
                "Unchanged and case-only renames are not supported.".into(),
            ));
        }
        for end in 1..parts.len() {
            let folder = parts[..end].join("/");
            let existing = planned_folders
                .entry(paths::key(&folder))
                .or_insert_with(|| folder.clone());
            if *existing != folder {
                return Err(fail(format!(
                    "Planned folders differ by case or Unicode normalization: {folder}"
                )));
            }
        }
    }
    let mut cache = ListingCache::new();
    for (index, row) in rows.iter().enumerate() {
        let fail = |error: String| (index, error);
        let parts = paths::split(&row.target, true).map_err(fail)?;
        if (1..parts.len()).any(|end| targets.contains(&paths::key(&parts[..end].join("/")))) {
            return Err(fail(format!(
                "A planned file blocks a destination folder: {}",
                row.target
            )));
        }
        current_source(root, row).map_err(fail)?;
        destination_parent(root, &parts, false, Some(&mut cache), &mut Vec::new()).map_err(fail)?;
    }
    Ok(())
}

fn execute(
    root: &OwnedFd,
    row: &PlanRow,
    method: Method,
    created: &mut Vec<String>,
) -> Result<(), String> {
    // Repeat every check immediately before each operation; no cached state.
    let source = current_source(root, row)?;
    let parts = paths::split(&row.target, true)?;
    let parent =
        destination_parent(root, &parts, true, None, created)?.expect("folders are created");
    let leaf = parts.last().expect("split returns at least one segment");
    let operation_error = |error: io::Error| match error.kind() {
        io::ErrorKind::AlreadyExists => exists_message(&row.target),
        _ => describe(error),
    };
    match method {
        Method::Native => {
            dir_ops::rename_no_replace(source.parent.as_fd(), &source.name, parent.as_fd(), leaf)
                .map_err(operation_error)
        }
        Method::Copy => {
            dir_ops::copy_exclusive(source.parent.as_fd(), &source.name, parent.as_fd(), leaf)
                .map_err(|error| operation_error(error) + SOURCE_KEPT)?;
            let copied = dir_ops::stat_at(parent.as_fd(), leaf).ok().flatten();
            if !copied.is_some_and(|copy| copy.kind == Kind::File && copy.size == row.size) {
                let _ = dir_ops::remove_file(parent.as_fd(), leaf);
                return Err(format!(
                    "Destination size verification failed.{SOURCE_KEPT}"
                ));
            }
            // Do not delete a source which changed while it was being copied.
            let unchanged = current_source(root, row).map_err(|error| error + COPY_REMAINS)?;
            dir_ops::remove_file(unchanged.parent.as_fd(), &unchanged.name)
                .map_err(|error| describe(error) + COPY_REMAINS)
        }
    }
}

pub fn apply(
    root: &Path,
    rows: &[PlanRow],
    method: Method,
    progress: &dyn Fn(usize, usize),
) -> Vec<RenameResult> {
    let result = |row: &PlanRow, error: Option<String>, created_folders| RenameResult {
        source: row.source.clone(),
        destination: row.target.clone(),
        success: error.is_none(),
        error,
        created_folders,
    };
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    let root = match dir_ops::open_root(root) {
        Ok(root) => root,
        Err(error) => {
            return vec![result(
                first,
                Some(format!(
                    "The folder is no longer available. {}",
                    describe(error)
                )),
                Vec::new(),
            )];
        }
    };
    if let Err((index, error)) = preflight(&root, rows) {
        return vec![result(&rows[index], Some(error), Vec::new())];
    }
    let mut results = Vec::with_capacity(rows.len());
    for row in rows {
        let mut created = Vec::new();
        let outcome = execute(&root, row, method, &mut created);
        let failed = outcome.is_err();
        results.push(result(row, outcome.err(), created));
        if failed {
            break;
        }
        progress(results.len(), rows.len());
    }
    results
}

/// Removes folders an earlier batch created, deepest first, if they are empty.
/// Folders that now contain anything are left alone.
pub fn remove_empty_folders(root: &Path, folders: &[String]) {
    let Ok(root) = dir_ops::open_root(root) else {
        return;
    };
    let mut folders: Vec<&String> = folders.iter().collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.matches('/').count()));
    folders.dedup();
    for folder in folders {
        let Ok(parts) = paths::split(folder, false) else {
            continue;
        };
        let (leaf, parents) = parts
            .split_last()
            .expect("split returns at least one segment");
        let Ok(start) = root.try_clone() else {
            return;
        };
        let parent = parents
            .iter()
            .try_fold(start, |dir, name| dir_ops::open_dir(dir.as_fd(), name));
        if let Ok(parent) = parent {
            let _ = dir_ops::remove_empty_dir(parent.as_fd(), leaf);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{ScannedFile, scan};
    use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::PathBuf};

    struct Fixture {
        dir: tempfile::TempDir,
        files: Vec<ScannedFile>,
    }

    impl Fixture {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            for (path, content) in files {
                let path = dir.path().join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, content).unwrap();
            }
            let files = scan(dir.path(), true, &|_, _| {}).unwrap();
            Self { dir, files }
        }

        fn path(&self, path: &str) -> PathBuf {
            self.dir.path().join(path)
        }

        fn read(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.path(path)).ok()
        }

        fn plan(&self, pairs: &[(&str, &str)]) -> Vec<PlanRow> {
            pairs
                .iter()
                .map(|(source, target)| {
                    let file = self.files.iter().find(|file| file.path == *source).unwrap();
                    PlanRow {
                        source: file.path.clone(),
                        target: (*target).into(),
                        identity: file.identity.clone(),
                        size: file.size,
                        last_modified: file.last_modified,
                    }
                })
                .collect()
        }

        fn apply(&self, pairs: &[(&str, &str)], method: Method) -> Vec<RenameResult> {
            apply(self.dir.path(), &self.plan(pairs), method, &|_, _| {})
        }

        /// Every entry and file content, to prove that nothing changed.
        fn snapshot(&self) -> BTreeMap<String, Option<String>> {
            fn walk(
                dir: &std::path::Path,
                prefix: &str,
                out: &mut BTreeMap<String, Option<String>>,
            ) {
                for entry in fs::read_dir(dir).unwrap() {
                    let entry = entry.unwrap();
                    let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
                    if entry.file_type().unwrap().is_dir() {
                        out.insert(format!("{path}/"), None);
                        walk(&entry.path(), &format!("{path}/"), out);
                    } else {
                        out.insert(path, fs::read_to_string(entry.path()).ok());
                    }
                }
            }
            let mut out = BTreeMap::new();
            walk(self.dir.path(), "", &mut out);
            out
        }

        fn lock(&self, path: &str) {
            fs::set_permissions(self.path(path), fs::Permissions::from_mode(0o555)).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // Unlock read-only folders so the temporary directory can be removed.
            for entry in fs::read_dir(self.dir.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    let _ = fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o755));
                }
            }
        }
    }

    fn error(results: &[RenameResult]) -> &str {
        assert!(!results[0].success, "expected a failure: {results:?}");
        results[0].error.as_deref().unwrap()
    }

    #[test]
    fn renames_natively_into_new_subfolders_and_reports_progress() {
        let fixture = Fixture::new(&[("old.txt", "hello, local files")]);
        let progress = std::cell::RefCell::new(Vec::new());
        let results = apply(
            fixture.dir.path(),
            &fixture.plan(&[("old.txt", "archive/2026/new.txt")]),
            Method::Native,
            &|done, total| progress.borrow_mut().push((done, total)),
        );
        assert_eq!(
            results,
            [RenameResult {
                source: "old.txt".into(),
                destination: "archive/2026/new.txt".into(),
                success: true,
                error: None,
                created_folders: vec!["archive".into(), "archive/2026".into()],
            }]
        );
        assert_eq!(fixture.read("old.txt"), None);
        assert_eq!(
            fixture.read("archive/2026/new.txt").as_deref(),
            Some("hello, local files")
        );
        assert_eq!(*progress.borrow(), [(1, 1)]);
    }

    #[test]
    fn undoes_native_renames_and_removes_only_the_folders_it_created() {
        let fixture = Fixture::new(&[("a.txt", "a"), ("b.txt", "b"), ("kept/existing.txt", "")]);
        let results = fixture.apply(
            &[("a.txt", "archive/2026/a.txt"), ("b.txt", "kept/b.txt")],
            Method::Native,
        );
        assert!(results.iter().all(|result| result.success));
        let undo: Vec<PlanRow> = fixture
            .plan(&[("a.txt", ""), ("b.txt", "")])
            .into_iter()
            .zip(&results)
            .map(|(row, result)| PlanRow {
                source: result.destination.clone(),
                target: row.source,
                ..row
            })
            .rev()
            .collect();
        let folders: Vec<String> = results
            .iter()
            .flat_map(|result| result.created_folders.clone())
            .collect();
        assert_eq!(folders, ["archive", "archive/2026"]);
        let undone = apply(fixture.dir.path(), &undo, Method::Native, &|_, _| {});
        assert!(undone.iter().all(|result| result.success), "{undone:?}");
        remove_empty_folders(fixture.dir.path(), &folders);
        assert_eq!(fixture.read("a.txt").as_deref(), Some("a"));
        assert_eq!(fixture.read("b.txt").as_deref(), Some("b"));
        assert!(!fixture.path("archive").exists());
        assert!(fixture.path("kept/existing.txt").exists());
    }

    #[test]
    fn keeps_created_folders_that_are_no_longer_empty() {
        let fixture = Fixture::new(&[("a.txt", "a")]);
        fs::create_dir_all(fixture.path("archive/2026")).unwrap();
        fs::write(fixture.path("archive/added-later.txt"), "").unwrap();
        remove_empty_folders(
            fixture.dir.path(),
            &["archive".into(), "archive/2026".into(), "../outside".into()],
        );
        assert!(!fixture.path("archive/2026").exists());
        assert!(fixture.path("archive/added-later.txt").exists());
    }

    #[test]
    fn copies_then_removes_the_source_keeping_the_modification_date() {
        let fixture = Fixture::new(&[("old.txt", "hello, local files")]);
        let modified = fs::metadata(fixture.path("old.txt"))
            .unwrap()
            .modified()
            .unwrap();
        let results = fixture.apply(&[("old.txt", "archive/new.txt")], Method::Copy);
        assert!(results[0].success, "{results:?}");
        assert_eq!(fixture.read("old.txt"), None);
        assert_eq!(
            fixture.read("archive/new.txt").as_deref(),
            Some("hello, local files")
        );
        assert_eq!(
            fs::metadata(fixture.path("archive/new.txt"))
                .unwrap()
                .modified()
                .unwrap(),
            modified
        );
    }

    #[test]
    fn refuses_an_existing_destination_in_any_case_before_making_any_writes() {
        for target in ["existing.txt", "EXISTING.TXT"] {
            for method in [Method::Native, Method::Copy] {
                let fixture =
                    Fixture::new(&[("a.txt", "a"), ("b.txt", "b"), ("existing.txt", "precious")]);
                let before = fixture.snapshot();
                let results = fixture.apply(&[("a.txt", "safe.txt"), ("b.txt", target)], method);
                assert!(error(&results).contains("already exists"));
                assert_eq!(fixture.snapshot(), before);
            }
        }
    }

    #[test]
    fn refuses_a_folder_as_destination_and_a_file_used_as_a_parent() {
        let fixture = Fixture::new(&[("old.txt", "old"), ("blocker", "file")]);
        fs::create_dir(fixture.path("folder")).unwrap();
        let before = fixture.snapshot();
        assert!(
            error(&fixture.apply(&[("old.txt", "folder")], Method::Copy))
                .contains("already exists")
        );
        assert!(
            error(&fixture.apply(&[("old.txt", "blocker/child.txt")], Method::Copy))
                .contains("blocks the destination folder")
        );
        assert_eq!(fixture.snapshot(), before);
    }

    #[test]
    fn never_follows_a_symlinked_destination_folder() {
        let fixture = Fixture::new(&[("old.txt", "old")]);
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), fixture.path("link")).unwrap();
        assert!(
            error(&fixture.apply(&[("old.txt", "link/escaped.txt")], Method::Native))
                .contains("blocks the destination folder")
        );
        assert!(fs::read_dir(outside.path()).unwrap().next().is_none());
        assert_eq!(fixture.read("old.txt").as_deref(), Some("old"));
    }

    #[test]
    fn rejects_conflicts_anywhere_in_the_full_plan() {
        let cases: [&[(&str, &str)]; 5] = [
            &[("a.txt", "one.txt"), ("b.txt", "ONE.txt")],
            &[("a.txt", "folder"), ("b.txt", "folder/b.txt")],
            &[("a.txt", "New/a.txt"), ("b.txt", "new/b.txt")],
            &[("a.txt", "b.txt"), ("b.txt", "c.txt")],
            &[("a.txt", "A.TXT")],
        ];
        for pairs in cases {
            let fixture = Fixture::new(&[("a.txt", "a"), ("b.txt", "b")]);
            let before = fixture.snapshot();
            error(&fixture.apply(pairs, Method::Native));
            assert_eq!(fixture.snapshot(), before, "{pairs:?}");
        }
    }

    #[test]
    fn rejects_unsafe_destinations() {
        for target in [
            "../escape.txt",
            "/absolute.txt",
            "one/../../escape.txt",
            "folder\\file.txt",
            "folder//file.txt",
            "C:/file.txt",
            "con.txt",
        ] {
            let fixture = Fixture::new(&[("old.txt", "old")]);
            let before = fixture.snapshot();
            error(&fixture.apply(&[("old.txt", target)], Method::Native));
            assert_eq!(fixture.snapshot(), before, "{target}");
        }
    }

    #[test]
    fn checks_every_source_for_changes_before_making_any_writes() {
        let fixture = Fixture::new(&[("a.txt", "a"), ("b.txt", "b")]);
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(fixture.path("b.txt"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let before = fixture.snapshot();
        assert!(
            error(&fixture.apply(
                &[("a.txt", "new-a.txt"), ("b.txt", "new-b.txt")],
                Method::Native
            ))
            .contains("Source changed since preview")
        );
        assert_eq!(fixture.snapshot(), before);
    }

    #[test]
    fn detects_a_replaced_source_even_when_size_and_date_match() {
        let fixture = Fixture::new(&[("old.txt", "hello")]);
        let modified = fs::metadata(fixture.path("old.txt"))
            .unwrap()
            .modified()
            .unwrap();
        fs::write(fixture.path("replacement"), "hello").unwrap();
        fs::File::options()
            .write(true)
            .open(fixture.path("replacement"))
            .unwrap()
            .set_modified(modified)
            .unwrap();
        fs::rename(fixture.path("replacement"), fixture.path("old.txt")).unwrap();
        let before = fixture.snapshot();
        assert!(
            error(&fixture.apply(&[("old.txt", "new.txt")], Method::Native))
                .contains("Source was replaced")
        );
        assert_eq!(fixture.snapshot(), before);
    }

    #[test]
    fn reports_a_missing_source() {
        let fixture = Fixture::new(&[("nested/old.txt", "old")]);
        fs::remove_dir_all(fixture.path("nested")).unwrap();
        assert!(
            error(&fixture.apply(&[("nested/old.txt", "new.txt")], Method::Native))
                .contains("Source no longer exists")
        );
    }

    #[test]
    fn preserves_the_original_when_the_copy_cannot_be_written() {
        let fixture = Fixture::new(&[("old.txt", "hello"), ("locked/keep.txt", "")]);
        fixture.lock("locked");
        let results = fixture.apply(&[("old.txt", "locked/new.txt")], Method::Copy);
        assert!(error(&results).contains("The source was not removed."));
        assert_eq!(fixture.read("old.txt").as_deref(), Some("hello"));
        assert_eq!(fixture.read("locked/new.txt"), None);
    }

    #[test]
    fn keeps_a_verified_copy_when_the_source_cannot_be_removed() {
        let fixture = Fixture::new(&[("source/old.txt", "hello")]);
        fixture.lock("source");
        let results = fixture.apply(&[("source/old.txt", "new.txt")], Method::Copy);
        assert!(error(&results).contains("verified copy remains"));
        assert_eq!(fixture.read("source/old.txt").as_deref(), Some("hello"));
        assert_eq!(fixture.read("new.txt").as_deref(), Some("hello"));
    }

    #[test]
    fn records_partial_completion_and_stops_on_the_first_failure() {
        for method in [Method::Native, Method::Copy] {
            let fixture = Fixture::new(&[
                ("a.txt", "a"),
                ("b.txt", "b"),
                ("c.txt", "c"),
                ("locked/keep.txt", ""),
            ]);
            fixture.lock("locked");
            let results = fixture.apply(
                &[
                    ("a.txt", "new-a.txt"),
                    ("b.txt", "locked/new-b.txt"),
                    ("c.txt", "new-c.txt"),
                ],
                method,
            );
            assert_eq!(
                results
                    .iter()
                    .map(|result| result.success)
                    .collect::<Vec<_>>(),
                [true, false]
            );
            assert_eq!(fixture.read("new-a.txt").as_deref(), Some("a"));
            assert_eq!(fixture.read("b.txt").as_deref(), Some("b"));
            assert_eq!(fixture.read("c.txt").as_deref(), Some("c"));
            assert_eq!(fixture.read("new-c.txt"), None);
        }
    }

    #[test]
    fn reports_an_unavailable_folder() {
        let fixture = Fixture::new(&[("old.txt", "old")]);
        let rows = fixture.plan(&[("old.txt", "new.txt")]);
        let results = apply(&fixture.path("missing"), &rows, Method::Native, &|_, _| {});
        assert!(error(&results).contains("no longer available"));
    }

    #[test]
    fn an_empty_plan_does_nothing() {
        assert!(
            apply(
                std::path::Path::new("/nonexistent"),
                &[],
                Method::Native,
                &|_, _| {}
            )
            .is_empty()
        );
    }
}
