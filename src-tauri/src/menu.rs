//! The native menu bar. Items that act on the web app are forwarded to it as
//! `menu` events; folder items are handled here.

use crate::folders::{self, RecentFolders};
use std::path::Path;
use tauri::{
    AppHandle, Emitter, Manager, Runtime,
    menu::{Menu, MenuEvent, MenuItemBuilder, PredefinedMenuItem, Submenu, SubmenuBuilder},
};

const WEBSITE: &str = "https://renameotron.com/";

const OPEN: &str = "CmdOrCtrl+O";
const REFRESH: &str = "CmdOrCtrl+R";
const REVEAL: &str = "CmdOrCtrl+Shift+R";
const TEMPLATES: &str = "CmdOrCtrl+T";
const ACTIVITY: &str = "CmdOrCtrl+Shift+A";
const HELP: &str = "CmdOrCtrl+Shift+/";
#[cfg(test)]
const SHORTCUTS: [&str; 6] = [OPEN, REFRESH, REVEAL, TEMPLATES, ACTIVITY, HELP];

fn item<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    label: &str,
    shortcut: Option<&str>,
) -> tauri::Result<tauri::menu::MenuItem<R>> {
    let builder = MenuItemBuilder::with_id(id, label);
    match shortcut {
        Some(shortcut) => builder.accelerator(shortcut).build(app),
        None => builder.build(app),
    }
}

/// "Photos — ~/Pictures", so folders with the same name stay distinguishable.
fn recent_label(path: &Path) -> String {
    let parent = path
        .parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default();
    let parent = match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && parent.starts_with(&home) => {
            format!("~{}", &parent[home.len()..])
        }
        _ => parent,
    };
    format!("{}  —  {parent}", folders::display_name(path))
}

fn recent_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Submenu<R>> {
    let recent = app.state::<RecentFolders>().list();
    let mut menu = SubmenuBuilder::new(app, "Open Recent");
    for (index, path) in recent.iter().enumerate() {
        menu = menu.item(&item(
            app,
            &format!("recent:{index}"),
            &recent_label(path),
            None,
        )?);
    }
    if !recent.is_empty() {
        menu = menu.separator();
    }
    menu.item(
        &MenuItemBuilder::with_id("recent-clear", "Clear Menu")
            .enabled(!recent.is_empty())
            .build(app)?,
    )
    .build()
}

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let app_menu = SubmenuBuilder::new(app, "renameotron")
        .about(None)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let file = SubmenuBuilder::new(app, "File")
        .item(&item(app, "open-folder", "Open Folder…", Some(OPEN))?)
        .item(&recent_menu(app)?)
        .separator()
        .item(&item(app, "refresh", "Refresh Folder", Some(REFRESH))?)
        .item(&item(
            app,
            "reveal-folder",
            "Show Folder in Finder",
            Some(REVEAL),
        )?)
        .separator()
        .item(&item(app, "undo-rename", "Undo Last Rename", None)?)
        .separator()
        .close_window()
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let view = SubmenuBuilder::new(app, "View")
        .item(&item(app, "templates", "Templates", Some(TEMPLATES))?)
        .item(&item(app, "activity", "Activity", Some(ACTIVITY))?)
        .separator()
        .item(&PredefinedMenuItem::fullscreen(app, None)?)
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .build()?;
    let help = SubmenuBuilder::new(app, "Help")
        .item(&item(app, "help", "How renameotron Works", Some(HELP))?)
        .item(&item(app, "website", "renameotron.com", None)?)
        .build()?;
    Menu::with_items(app, &[&app_menu, &file, &edit, &view, &window, &help])
}

/// Rebuilds the menu, for example after Open Recent changed.
pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(menu) = build(app) {
        let _ = app.set_menu(menu);
    }
}

pub fn handle<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    let id = event.id().as_ref();
    if let Some(index) = id.strip_prefix("recent:") {
        let recent = app.state::<RecentFolders>().list();
        if let Some(path) = index
            .parse::<usize>()
            .ok()
            .and_then(|index| recent.get(index))
        {
            folders::open_and_announce(app, path);
        }
        return;
    }
    match id {
        "recent-clear" => app.state::<RecentFolders>().clear(app),
        "website" => {
            let _ = tauri_plugin_opener::open_url(WEBSITE, None::<&str>);
        }
        _ => {
            let _ = app.emit("menu", id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_is_a_valid_accelerator() {
        for shortcut in SHORTCUTS {
            assert!(
                shortcut.parse::<muda::accelerator::Accelerator>().is_ok(),
                "{shortcut}"
            );
        }
    }

    #[test]
    fn labels_recent_folders_with_their_location() {
        assert!(recent_label(Path::new("/tmp/Photos")).starts_with("Photos  —  /tmp"));
    }
}
