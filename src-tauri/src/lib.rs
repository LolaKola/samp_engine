mod app;
pub use app::AppState;

mod asset_browser;
mod codegen_rs;
mod compile;
mod filesystem;
mod gta_assets;
mod project;
mod server_proc;

mod dff_parser;
mod inc_parser;
mod txd_parser;

mod commands;
mod vulkan;

mod visual;

use project::{
    append_log, list_project_tree, read_project_text, save_manifest, write_project_text,
    ProjectManifest, TreeNode, PROJECT_FILE,
};
use server_proc::stop_server;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::vulkan::renderer;

const MAX_VISUAL_GRAPH_NODES: usize = 20_000;
const MAX_VISUAL_GRAPH_CONNECTIONS: usize = 40_000;
const MAX_VISUAL_GRAPH_FUNCTIONS: usize = 256;
const MAX_VISUAL_GRAPH_VARIABLES: usize = 4_096;
const MAX_VISUAL_GRAPH_PINS: usize = 256;
const MAX_VISUAL_GRAPH_STRING_BYTES: usize = 4_096;
const MAX_VISUAL_GRAPH_ID_BYTES: usize = 128;

fn stop_vulkan_renderer(state: &AppState) -> Result<(), String> {
    let handle = state
        .renderer
        .lock()
        .map_err(|error| error.to_string())?
        .take();

    if let Some(handle) = handle {
        renderer::stop(handle).map_err(|error| format!("{error:#}"))?;
    }

    Ok(())
}

fn resource_root_dir(app: &AppHandle) -> Option<PathBuf> {
    let candidates = [
        app.path().resource_dir().ok().map(|p| p.join("resources")),
        app.path().resource_dir().ok(),
        Some(PathBuf::from("resources")),
        Some(PathBuf::from("src-tauri/resources")),
    ];
    candidates.into_iter().flatten().find(|p| p.is_dir())
}

fn resource_pawno_dir(app: &AppHandle) -> Option<PathBuf> {
    resource_root_dir(app)
        .map(|p| p.join("pawno"))
        .filter(|p| p.is_dir())
        .or_else(|| {
            let candidates = [
                Some(PathBuf::from("resources/pawno")),
                Some(PathBuf::from("src-tauri/resources/pawno")),
            ];
            candidates.into_iter().flatten().find(|p| p.is_dir())
        })
}

fn resource_include_dir(app: &AppHandle) -> Option<PathBuf> {
    resource_pawno_dir(app)
        .map(|p| p.join("include"))
        .filter(|p| p.is_dir())
}

#[tauri::command]
fn save_project_manifest(
    root: String,
    manifest: ProjectManifest,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    save_manifest(&active_root, &manifest)
}

#[tauri::command]
fn read_project_file(
    root: String,
    relative_path: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    read_project_text(&active_root, &relative_path)
}

#[tauri::command]
fn write_project_file(
    root: String,
    relative_path: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    write_project_text(&active_root, &relative_path, &content)
}

#[tauri::command]
fn project_tree(
    root: String,
    max_depth: Option<u32>,
    state: State<'_, AppState>,
) -> Result<Vec<TreeNode>, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    // Не позволяем запросить чрезмерно глубокий обход дерева.
    let max_depth = max_depth.unwrap_or(5).min(10);

    list_project_tree(&active_root, max_depth)
}

#[tauri::command]
fn log_message(
    root: String,
    file: String,
    message: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    append_log(&active_root, &file, &message)
}

#[tauri::command]
fn project_file_name() -> String {
    PROJECT_FILE.into()
}

#[tauri::command]
fn open_path_native(path: String) -> Result<(), String> {
    open::that(&path).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if let Err(error) = stop_server() {
                    // Не закрываем окно, пока сервер ещё может работать.
                    api.prevent_close();

                    let _ = window.emit("server-shutdown-error", error);
                } else {
                    let state = window.state::<AppState>();

                    if let Err(error) = stop_vulkan_renderer(state.inner()) {
                        api.prevent_close();
                        let _ = window.emit("vulkan-shutdown-error", error);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            save_project_manifest,
            read_project_file,
            commands::visual::read_external_graph,
            commands::visual::write_external_graph,
            write_project_file,
            project_tree,
            log_message,
            commands::pawn::parse_include_file,
            commands::pawn::index_includes,
            commands::compiler::compile_script,
            commands::compiler::detect_pawncc,
            project_file_name,
            commands::server::start_samp_server,
            commands::server::stop_samp_server,
            commands::server::get_server_status,
            commands::server::get_server_metrics,
            commands::server::get_server_log,
            commands::visual::generate_pawn_from_json,
            open_path_native,
            commands::assets::gta_asset_lists,
            commands::assets::scan_asset_catalog,
            commands::assets::load_gta_dff_mesh,
            commands::assets::list_gta_img,
            commands::assets::scan_gta_sa,
            commands::project::create_new_project,
            commands::project::open_existing_project,
            commands::project::get_active_project,
            commands::project::close_active_project,
            commands::greet,
            commands::init_vulkan,
            commands::init_asset_preview,
            commands::resize_vulkan,
            commands::resize_asset_preview,
            commands::stop_vulkan,
            commands::stop_asset_preview,
            commands::vk_load_texture,
            commands::vk_spawn_object,
            commands::vk_replace_scene,
            commands::vk_reset_camera,
            commands::vk_preview_object,
            commands::vk_clear_asset_preview,
            commands::vk_set_visible,
            commands::vk_list_txd_rasters,
            commands::vk_apply_texture,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            // Дополнительная страховка для программных запросов выхода,
            // которые не проходят через обычное закрытие окна.
            if let Err(error) = stop_server() {
                let _ = app_handle.emit("server-shutdown-error", error);
                api.prevent_exit();
            } else {
                let state = app_handle.state::<AppState>();

                if let Err(error) = stop_vulkan_renderer(state.inner()) {
                    let _ = app_handle.emit("vulkan-shutdown-error", error);
                    api.prevent_exit();
                }
            }
        }
    });
}

#[cfg(test)]
mod app_state_tests {
    use super::AppState;

    fn create_state() -> AppState {
        AppState::new()
    }

    #[test]
    fn active_project_is_none_initially() {
        let state = create_state();

        assert!(state.active_project_root().unwrap().is_none());
    }

    #[test]
    fn stores_canonical_active_project_root() {
        let state = create_state();
        let root = std::env::current_dir().unwrap();

        state
            .set_active_project_root(&root.to_string_lossy())
            .unwrap();

        assert_eq!(
            state.active_project_root().unwrap(),
            Some(root.canonicalize().unwrap())
        );
    }

    #[test]
    fn rejects_file_as_project_root() {
        let state = create_state();
        let file = std::env::current_exe().unwrap();

        assert!(state
            .set_active_project_root(&file.to_string_lossy())
            .is_err());
    }

    #[test]
    fn clears_active_project_root() {
        let state = create_state();
        let root = std::env::current_dir().unwrap();

        state
            .set_active_project_root(&root.to_string_lossy())
            .unwrap();

        state.clear_active_project_root().unwrap();

        assert!(state.active_project_root().unwrap().is_none());
    }
}
