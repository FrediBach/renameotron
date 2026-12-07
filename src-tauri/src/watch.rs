//! Watches the open folder so the preview refreshes when files change elsewhere.

use notify_debouncer_mini::{
    DebounceEventResult, Debouncer, new_debouncer,
    notify::{RecommendedWatcher, RecursiveMode},
};
use std::{path::Path, sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Runtime};

#[derive(Default)]
pub struct FolderWatcher(Mutex<Option<Debouncer<RecommendedWatcher>>>);

impl FolderWatcher {
    /// Replaces the current watch. `None` stops watching.
    pub fn watch<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        folder: Option<&Path>,
        recursive: bool,
    ) -> Result<(), String> {
        let mut current = self.0.lock().expect("watcher lock");
        *current = None;
        let Some(folder) = folder else { return Ok(()) };
        let app = app.clone();
        let mut debouncer = new_debouncer(
            Duration::from_millis(600),
            move |result: DebounceEventResult| {
                if result.is_ok() {
                    let _ = app.emit("folder-changed", ());
                }
            },
        )
        .map_err(|error| error.to_string())?;
        let mode = if recursive {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        debouncer
            .watcher()
            .watch(folder, mode)
            .map_err(|error| error.to_string())?;
        *current = Some(debouncer);
        Ok(())
    }
}
