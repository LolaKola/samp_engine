mod app;
pub use app::{AppState, ProjectSessionPhase, ProjectSessionSnapshot};

mod asset_browser;
mod asset_cache;
mod codegen_rs;
mod compile;
mod filesystem;
mod gta_assets;
mod gta_world;
mod jobs;
mod project;
mod server_proc;

mod dff_parser;
mod inc_parser;
mod txd_parser;

mod commands;

pub mod diagnostics;
pub mod pawn;

mod vulkan;

/// Visual Graph: модель данных, валидация и типизированный compiler IR.
pub mod visual;

use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};

use crate::vulkan::renderer;

const MAX_VISUAL_GRAPH_NODES: usize = 20_000;
const MAX_VISUAL_GRAPH_CONNECTIONS: usize = 40_000;
const MAX_VISUAL_GRAPH_FUNCTIONS: usize = 256;
const MAX_VISUAL_GRAPH_VARIABLES: usize = 4_096;
const MAX_VISUAL_GRAPH_PINS: usize = 256;
const MAX_VISUAL_GRAPH_STRING_BYTES: usize = 4_096;
const MAX_VISUAL_GRAPH_ID_BYTES: usize = 128;

pub(crate) fn stop_vulkan_renderer(state: &AppState) -> Result<(), String> {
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();

                // Пока Frontend не сохранил проект,
                // запрещаем закрытие окна.
                if !state.shutdown_authorized() {
                    api.prevent_close();

                    // Отправляем только одно событие на серию запросов закрытия.
                    if state.begin_shutdown_request() {
                        if let Err(error) = window.emit("application-close-requested", ()) {
                            state.cancel_shutdown_request();

                            eprintln!(
                                "Не удалось отправить запрос сохранения перед выходом: {error}"
                            );
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::project::save_project_manifest,
            commands::project::save_visual_artifact_bundle,
            commands::project::validate_visual_artifact_bundle,
            commands::project::read_project_file,
            commands::visual::read_external_graph,
            commands::visual::write_external_graph,
            commands::project::write_project_file,
            commands::project::project_tree,
            commands::project::log_message,
            commands::pawn::parse_include_file,
            commands::pawn::index_includes,
            commands::pawn::index_pawn_workspace,
            commands::pawn::pawn_document_completion,
            commands::pawn::pawn_document_analysis,
            commands::pawn::pawn_document_hover,
            commands::pawn::pawn_document_definition,
            commands::pawn::pawn_document_references,
            commands::pawn::pawn_workspace_search_symbols,
            commands::pawn::pawn_workspace_search_include_symbols,
            commands::pawn::pawn_workspace_search_include_callable_symbols,
            commands::pawn::pawn_document_open,
            commands::pawn::pawn_document_close,
            commands::pawn::pawn_debug_create_session,
            commands::pawn::pawn_debug_get_session,
            commands::pawn::pawn_debug_list_sessions,
            commands::pawn::pawn_debug_remove_session,
            commands::pawn::pawn_debug_runtime_capabilities,
            commands::pawn::pawn_debug_attach_runtime,
            commands::pawn::pawn_debug_execute,
            commands::pawn::pawn_debug_detach_runtime,
            commands::pawn::pawn_debug_upsert_breakpoint,
            commands::pawn::pawn_debug_remove_breakpoint,
            commands::pawn::pawn_debug_upsert_watch,
            commands::pawn::pawn_debug_remove_watch,
            commands::compiler::compile_script,
            commands::compiler::compile_script_with_source_map,
            commands::compiler::start_compile_script,
            commands::compiler::start_compile_script_with_source_map,
            commands::jobs::list_background_jobs,
            commands::jobs::get_background_job,
            commands::jobs::acknowledge_background_job_result,
            commands::jobs::cancel_background_job,
            commands::jobs::clear_finished_background_jobs,
            commands::assets::start_asset_catalog_scan,
            commands::pawn::start_pawn_workspace_index,
            commands::compiler::detect_pawncc,
            commands::project::project_file_name,
            commands::server::start_samp_server,
            commands::server::stop_samp_server,
            commands::server::get_server_status,
            commands::server::get_server_metrics,
            commands::server::get_server_log,
            commands::visual::analyze_visual_incremental_changes,
            commands::visual::generate_pawn_from_json,
            commands::visual::generate_pawn_with_source_map_from_json,
            commands::app::open_path_native,
            commands::assets::gta_asset_lists,
            commands::assets::scan_asset_catalog,
            commands::assets::load_gta_dff_mesh,
            commands::assets::list_gta_img,
            commands::assets::scan_gta_sa,
            commands::world::load_gta_world,
            commands::project::create_new_project,
            commands::project::open_existing_project,
            commands::project::create_new_project_with_session,
            commands::project::open_existing_project_with_session,
            commands::project::get_active_project,
            commands::project::get_project_session,
            commands::project::close_active_project,
            commands::app::greet,
            commands::app::is_application_close_requested,
            commands::app::confirm_application_close,
            commands::app::cancel_application_close,
            commands::vulkan::init_vulkan,
            commands::vulkan::init_asset_preview,
            commands::vulkan::get_vulkan_renderer_status,
            commands::vulkan::resize_vulkan,
            commands::vulkan::resize_asset_preview,
            commands::vulkan::stop_vulkan,
            commands::vulkan::stop_asset_preview,
            commands::vulkan::vk_load_texture,
            commands::vulkan::vk_spawn_object,
            commands::vulkan::vk_replace_scene,
            commands::vulkan::vk_append_scene,
            commands::vulkan::vk_set_selection,
            commands::vulkan::vk_set_locked_objects,
            commands::vulkan::vk_set_gizmo_mode,
            commands::vulkan::vk_set_gizmo_snap_settings,
            commands::vulkan::vk_focus_camera,
            commands::vulkan::vk_reset_camera,
            commands::vulkan::vk_preview_object,
            commands::vulkan::vk_clear_asset_preview,
            commands::vulkan::vk_set_visible,
            commands::vulkan::vk_list_txd_rasters,
            commands::vulkan::vk_apply_texture,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            let state = app_handle.state::<AppState>();

            // Перехватываем также программные запросы выхода,
            // которые не проходят через обычное закрытие окна.
            if !state.shutdown_authorized() {
                api.prevent_exit();

                if state.begin_shutdown_request() {
                    if let Err(error) = app_handle.emit("application-close-requested", ()) {
                        state.cancel_shutdown_request();

                        eprintln!("Не удалось отправить запрос сохранения перед выходом: {error}");
                    }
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

    #[test]
    fn shutdown_requires_an_active_request() {
        let state = create_state();

        assert!(!state.shutdown_authorized());
        assert!(!state.shutdown_request_pending());

        assert!(state.authorize_shutdown().is_err());
    }

    #[test]
    fn shutdown_request_is_single_and_retryable() {
        let state = create_state();

        // Первый запрос принимается.
        assert!(state.begin_shutdown_request());

        // Повторный запрос не создаёт второе событие.
        assert!(!state.begin_shutdown_request());

        assert!(state.shutdown_request_pending());

        // После подтверждения закрытие разрешено.
        assert!(state.authorize_shutdown().is_ok());
        assert!(state.shutdown_authorized());

        // При отмене разрешение и pending-состояние сбрасываются.
        state.cancel_shutdown_request();

        assert!(!state.shutdown_authorized());
        assert!(!state.shutdown_request_pending());

        // Новый запрос можно выполнить повторно.
        assert!(state.begin_shutdown_request());
    }
}
