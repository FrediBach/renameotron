#[cfg(not(unix))]
compile_error!(
    "Native file operations are implemented for macOS and Linux. Windows needs a dir_ops implementation."
);

mod commands;
pub mod dir_ops;
mod folders;
pub mod image_metadata;
mod menu;
pub mod paths;
pub mod plan;
pub mod scan;
mod watch;

use tauri::{DragDropEvent, Emitter, Manager, WindowEvent};

/// The app's configuration and capabilities. The macro may only be expanded once.
pub(crate) fn context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(folders::Roots::default())
        .manage(watch::FolderWatcher::default())
        .invoke_handler(tauri::generate_handler![
            commands::pick_folder,
            commands::scan_directory,
            commands::apply_rename_plan,
            commands::undo_renames,
            commands::watch_folder,
            commands::reveal,
            commands::open_external,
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
            app.manage(folders::RecentFolders::load(app.handle()));
            app.set_menu(menu::build(app.handle())?)?;
            app.on_menu_event(menu::handle);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Dropping a folder opens it; dropping files opens the folder they are in.
            let WindowEvent::DragDrop(drop) = event else {
                return;
            };
            let app = window.app_handle();
            match drop {
                DragDropEvent::Enter { .. } => {
                    let _ = app.emit("drag-hover", true);
                }
                DragDropEvent::Leave => {
                    let _ = app.emit("drag-hover", false);
                }
                DragDropEvent::Drop { paths, .. } => {
                    let _ = app.emit("drag-hover", false);
                    let folder = paths.first().and_then(|path| {
                        if path.is_dir() {
                            Some(path.as_path())
                        } else {
                            path.parent()
                        }
                    });
                    if let Some(folder) = folder {
                        folders::open_and_announce(app, folder);
                    }
                }
                _ => {}
            }
        })
        .run(context())
        .expect("error while running renameotron");
}
