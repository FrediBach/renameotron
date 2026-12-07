//! Commands the web view may call. The web view never sends absolute paths: it
//! refers to a folder the user picked by its ID, and to files by relative path.

use crate::{
    plan::{self, Method, PlanRow, RenameResult},
    scan::{self, ScannedFile},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tauri::{AppHandle, State, ipc::Channel};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;

/// Folders the user picked in this session, by ID.
#[derive(Default)]
pub struct Roots {
    next: AtomicU64,
    paths: Mutex<HashMap<String, PathBuf>>,
}

impl Roots {
    fn add(&self, path: PathBuf) -> String {
        let id = format!("folder-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1);
        self.paths
            .lock()
            .expect("roots lock")
            .insert(id.clone(), path);
        id
    }

    fn get(&self, id: &str) -> Result<PathBuf, String> {
        self.paths
            .lock()
            .expect("roots lock")
            .get(id)
            .cloned()
            .ok_or_else(|| "Open the folder again.".to_owned())
    }
}

#[derive(Serialize)]
pub struct PickedFolder {
    id: String,
    name: String,
}

#[derive(Clone, Serialize)]
pub struct Progress {
    done: usize,
    total: usize,
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn pick_folder(
    app: AppHandle,
    roots: State<'_, Roots>,
) -> Result<Option<PickedFolder>, String> {
    let picked = blocking(move || {
        app.dialog()
            .file()
            .set_title("Open a folder to rename files in")
            .blocking_pick_folder()
    })
    .await?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|error| error.to_string())?;
    let path = path
        .canonicalize()
        .map_err(|error| format!("Could not open that folder: {error}"))?;
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    Ok(Some(PickedFolder {
        id: roots.add(path),
        name,
    }))
}

#[tauri::command]
pub async fn scan_directory(
    roots: State<'_, Roots>,
    root_id: String,
    recursive: bool,
    on_progress: Channel<Progress>,
) -> Result<Vec<ScannedFile>, String> {
    let root = roots.get(&root_id)?;
    blocking(move || {
        scan::scan(&root, recursive, &|done, total| {
            let _ = on_progress.send(Progress { done, total });
        })
    })
    .await?
}

#[tauri::command]
pub async fn apply_rename_plan(
    roots: State<'_, Roots>,
    root_id: String,
    rows: Vec<PlanRow>,
    method: Method,
    on_progress: Channel<Progress>,
) -> Result<Vec<RenameResult>, String> {
    let root = roots.get(&root_id)?;
    blocking(move || {
        plan::apply(&root, &rows, method, &|done, total| {
            let _ = on_progress.send(Progress { done, total });
        })
    })
    .await
}

#[tauri::command]
pub async fn save_text_file(
    app: AppHandle,
    name: String,
    contents: String,
) -> Result<bool, String> {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_owned());
    let picked = blocking(move || {
        let mut dialog = app.dialog().file().set_file_name(&name);
        if let Some(extension) = &extension {
            dialog = dialog.add_filter(extension.to_uppercase(), &[extension.as_str()]);
        }
        dialog.blocking_save_file()
    })
    .await?;
    let Some(picked) = picked else {
        return Ok(false);
    };
    let path = picked.into_path().map_err(|error| error.to_string())?;
    std::fs::write(&path, contents)
        .map_err(|error| format!("Could not save {}: {error}", path.display()))?;
    Ok(true)
}

#[tauri::command]
pub fn copy_text(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard()
        .write_text(text)
        .map_err(|error| error.to_string())
}

/// Calls commands through Tauri's IPC layer with the app's real configuration
/// and capabilities, exactly as src/lib/platform/desktop.ts sends them.
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use tauri::{
        Manager, WebviewWindow, WebviewWindowBuilder,
        ipc::{CallbackFn, InvokeBody},
        test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder},
        webview::InvokeRequest,
    };

    fn app() -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
        let app = mock_builder()
            .manage(Roots::default())
            .invoke_handler(tauri::generate_handler![scan_directory, apply_rename_plan])
            .build(crate::context())
            .unwrap();
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        (app, window)
    }

    fn invoke(window: &WebviewWindow<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };
        get_ipc_response(window, request).map(|response| response.deserialize::<Value>().unwrap())
    }

    #[test]
    fn scans_and_renames_through_the_ipc_layer() {
        let (app, window) = app();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("IMG_1.jpg"), "photo").unwrap();
        let root_id = app.state::<Roots>().add(dir.path().canonicalize().unwrap());

        let files = invoke(
            &window,
            "scan_directory",
            json!({ "rootId": root_id, "recursive": false, "onProgress": "__CHANNEL__:1" }),
        )
        .unwrap();
        let file = &files[0];
        assert_eq!(
            (
                file["path"].as_str(),
                file["type"].as_str(),
                file["size"].as_u64()
            ),
            (Some("IMG_1.jpg"), Some("image/jpeg"), Some(5))
        );
        assert!(file["lastModified"].is_i64() && file["identity"].is_string());

        let rows = json!([{ "source": "IMG_1.jpg", "target": "photos/one.jpg", "identity": file["identity"], "size": 5, "lastModified": file["lastModified"] }]);
        let results = invoke(&window, "apply_rename_plan", json!({ "rootId": root_id, "rows": rows, "method": "native", "onProgress": "__CHANNEL__:2" })).unwrap();
        assert_eq!(
            results,
            json!([{ "source": "IMG_1.jpg", "destination": "photos/one.jpg", "success": true }])
        );
        assert!(dir.path().join("photos/one.jpg").exists());
    }

    #[test]
    fn rejects_unknown_folders() {
        let (_app, window) = app();
        let error = invoke(
            &window,
            "scan_directory",
            json!({ "rootId": "folder-99", "recursive": false, "onProgress": "__CHANNEL__:1" }),
        )
        .unwrap_err();
        assert_eq!(error, json!("Open the folder again."));
    }
}
