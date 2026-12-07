//! Folders the user opened: by the picker, by dropping them on the window, or
//! from Open Recent. Only these folders can be scanned or changed.

use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tauri::{AppHandle, Emitter, Manager, Runtime};

const MAX_RECENT: usize = 8;

/// Folders opened in this session, by ID.
#[derive(Default)]
pub struct Roots {
    next: AtomicU64,
    paths: Mutex<HashMap<String, PathBuf>>,
}

impl Roots {
    pub fn add(&self, path: PathBuf) -> String {
        let id = format!("folder-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1);
        self.paths
            .lock()
            .expect("roots lock")
            .insert(id.clone(), path);
        id
    }

    pub fn get(&self, id: &str) -> Result<PathBuf, String> {
        self.paths
            .lock()
            .expect("roots lock")
            .get(id)
            .cloned()
            .ok_or_else(|| "Open the folder again.".to_owned())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct OpenedFolder {
    pub id: String,
    pub name: String,
}

/// Recently opened folders, most recent first, kept across launches.
#[derive(Default)]
pub struct RecentFolders(Mutex<Vec<PathBuf>>);

fn recent_file<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("recent-folders.json"))
}

impl RecentFolders {
    pub fn load<R: Runtime>(app: &AppHandle<R>) -> Self {
        let paths = recent_file(app)
            .and_then(|file| fs::read(file).ok())
            .and_then(|bytes| serde_json::from_slice::<Vec<PathBuf>>(&bytes).ok())
            .unwrap_or_default();
        Self(Mutex::new(paths.into_iter().take(MAX_RECENT).collect()))
    }

    pub fn list(&self) -> Vec<PathBuf> {
        self.0.lock().expect("recent lock").clone()
    }

    fn update<R: Runtime>(&self, app: &AppHandle<R>, change: impl FnOnce(&mut Vec<PathBuf>)) {
        let paths = {
            let mut paths = self.0.lock().expect("recent lock");
            change(&mut paths);
            paths.truncate(MAX_RECENT);
            paths.clone()
        };
        if let Some(file) = recent_file(app) {
            let _ = file.parent().map(fs::create_dir_all);
            let _ = fs::write(file, serde_json::to_vec(&paths).unwrap_or_default());
        }
        crate::menu::refresh(app);
    }

    pub fn push<R: Runtime>(&self, app: &AppHandle<R>, path: &Path) {
        self.update(app, |paths| {
            paths.retain(|existing| existing != path);
            paths.insert(0, path.to_owned());
        });
    }

    pub fn remove<R: Runtime>(&self, app: &AppHandle<R>, path: &Path) {
        self.update(app, |paths| paths.retain(|existing| existing != path));
    }

    pub fn clear<R: Runtime>(&self, app: &AppHandle<R>) {
        self.update(app, Vec::clear);
    }
}

/// The folder's name, as Finder shows it.
pub fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Registers a folder the user chose, and remembers it under Open Recent.
pub fn open<R: Runtime>(app: &AppHandle<R>, path: &Path) -> Result<OpenedFolder, String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("Could not open {}: {error}", display_name(path)))?;
    if !path.is_dir() {
        return Err(format!("{} is not a folder.", display_name(&path)));
    }
    let id = app.state::<Roots>().add(path.clone());
    app.state::<RecentFolders>().push(app, &path);
    Ok(OpenedFolder {
        id,
        name: display_name(&path),
    })
}

/// Opens a folder outside the web view's request (a drop or a menu item) and
/// tells the web view, which decides whether it can switch folders now.
pub fn open_and_announce<R: Runtime>(app: &AppHandle<R>, path: &Path) {
    let result = open(app, path);
    if result.is_err() {
        app.state::<RecentFolders>().remove(app, path);
    }
    let _ = match result {
        Ok(folder) => app.emit("folder-opened", folder),
        Err(message) => app.emit("open-failed", message),
    };
}
