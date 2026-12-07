#[cfg(not(unix))]
compile_error!(
    "Native file operations are implemented for macOS and Linux. Windows needs a dir_ops implementation."
);

mod commands;
pub mod dir_ops;
pub mod image_metadata;
pub mod paths;
pub mod plan;
pub mod scan;

/// The app's configuration and capabilities. The macro may only be expanded once.
pub(crate) fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(commands::Roots::default())
        .invoke_handler(tauri::generate_handler![
            commands::pick_folder,
            commands::scan_directory,
            commands::apply_rename_plan,
            commands::save_text_file,
            commands::copy_text,
        ])
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .run(context())
        .expect("error while running renameotron");
}
