fn main() {
    // Only the commands listed here exist for the web view, and each one must
    // also be granted in capabilities/default.json.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "pick_folder",
            "scan_directory",
            "apply_rename_plan",
            "save_text_file",
            "copy_text",
            "undo_renames",
            "watch_folder",
            "reveal",
            "open_external",
        ]),
    ))
    .expect("failed to run tauri-build");
}
