//! Commands the web view may call. The web view never sends absolute paths: it
//! refers to a folder the user opened by its ID, and to files by relative path.

use crate::{
    folders::{self, OpenedFolder, Roots},
    paths,
    plan::{self, Method, PlanRow, RenameResult},
    scan::{self, ScannedFile},
    watch::FolderWatcher,
};
use serde::Serialize;
use tauri::{AppHandle, State, Url, ipc::Channel};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;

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

fn report(channel: Channel<Progress>) -> impl Fn(usize, usize) + Sync {
    move |done, total| {
        let _ = channel.send(Progress { done, total });
    }
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Result<Option<OpenedFolder>, String> {
    let dialog = app.clone();
    let picked = blocking(move || {
        dialog
            .dialog()
            .file()
            .set_title("Open a folder to rename files in")
            .blocking_pick_folder()
    })
    .await?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|error| error.to_string())?;
    folders::open(&app, &path).map(Some)
}

#[tauri::command]
pub async fn scan_directory(
    roots: State<'_, Roots>,
    root_id: String,
    recursive: bool,
    on_progress: Channel<Progress>,
) -> Result<Vec<ScannedFile>, String> {
    let root = roots.get(&root_id)?;
    blocking(move || scan::scan(&root, recursive, &report(on_progress))).await?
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
    blocking(move || plan::apply(&root, &rows, method, &report(on_progress))).await
}

/// Renames files back, then removes the folders the batch created if they are empty.
#[tauri::command]
pub async fn undo_renames(
    roots: State<'_, Roots>,
    root_id: String,
    rows: Vec<PlanRow>,
    folders: Vec<String>,
    on_progress: Channel<Progress>,
) -> Result<Vec<RenameResult>, String> {
    let root = roots.get(&root_id)?;
    blocking(move || {
        let results = plan::apply(&root, &rows, Method::Native, &report(on_progress));
        plan::remove_empty_folders(&root, &folders);
        results
    })
    .await
}

#[tauri::command]
pub fn watch_folder(
    app: AppHandle,
    roots: State<'_, Roots>,
    watcher: State<'_, FolderWatcher>,
    root_id: Option<String>,
    recursive: bool,
) -> Result<(), String> {
    let root = root_id.map(|id| roots.get(&id)).transpose()?;
    watcher.watch(&app, root.as_deref(), recursive)
}

/// Shows the folder, or a file in it, in Finder.
#[tauri::command]
pub fn reveal(
    roots: State<'_, Roots>,
    root_id: String,
    path: Option<String>,
) -> Result<(), String> {
    let mut target = roots.get(&root_id)?;
    if let Some(path) = path {
        target.extend(paths::split(&path, false)?);
    }
    if !target.exists() {
        return Err(format!(
            "{} no longer exists.",
            folders::display_name(&target)
        ));
    }
    tauri_plugin_opener::reveal_item_in_dir(&target).map_err(|error| error.to_string())
}

/// Opens a web link in the default browser instead of inside the app window.
#[tauri::command]
pub fn open_external(url: String) -> Result<(), String> {
    let parsed = Url::parse(&url).map_err(|_| "That link is not valid.".to_owned())?;
    if !matches!(parsed.scheme(), "https" | "mailto") {
        return Err("Only https and mailto links can be opened.".into());
    }
    tauri_plugin_opener::open_url(parsed.as_str(), None::<&str>).map_err(|error| error.to_string())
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
            .invoke_handler(tauri::generate_handler![
                scan_directory,
                apply_rename_plan,
                undo_renames,
                open_external
            ])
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
            json!([{ "source": "IMG_1.jpg", "destination": "photos/one.jpg", "success": true, "createdFolders": ["photos"] }])
        );
        assert!(dir.path().join("photos/one.jpg").exists());
    }

    #[test]
    fn undoes_a_rename_through_the_ipc_layer() {
        let (app, window) = app();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "a").unwrap();
        let root_id = app.state::<Roots>().add(dir.path().canonicalize().unwrap());
        let files = invoke(
            &window,
            "scan_directory",
            json!({ "rootId": root_id, "recursive": false, "onProgress": "__CHANNEL__:1" }),
        )
        .unwrap();
        let file = &files[0];
        let row = |source: &str, target: &str| json!({ "source": source, "target": target, "identity": file["identity"], "size": 1, "lastModified": file["lastModified"] });
        let results = invoke(&window, "apply_rename_plan", json!({ "rootId": root_id, "rows": [row("a.txt", "new/b.txt")], "method": "native", "onProgress": "__CHANNEL__:2" })).unwrap();
        assert_eq!(results[0]["createdFolders"], json!(["new"]));
        let undone = invoke(&window, "undo_renames", json!({ "rootId": root_id, "rows": [row("new/b.txt", "a.txt")], "folders": ["new"], "onProgress": "__CHANNEL__:3" })).unwrap();
        assert_eq!(undone[0]["success"], json!(true));
        assert!(dir.path().join("a.txt").exists() && !dir.path().join("new").exists());
    }

    #[test]
    fn opens_only_https_and_mailto_links() {
        let (_app, window) = app();
        for url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "http://example.com",
            "not a url",
        ] {
            assert!(
                invoke(&window, "open_external", json!({ "url": url })).is_err(),
                "{url}"
            );
        }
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
