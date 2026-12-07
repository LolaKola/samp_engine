mod compile;
mod project;
mod server_proc;
mod gta_assets;
mod codegen_rs;

mod inc_parser;
mod dff_parser;
mod txd_parser;

mod vulkan;
mod commands;

use compile::{compile_pwn, CompileResult};
use inc_parser::{index_include_dirs, parse_inc_file, IncFileInfo, IncIndex};
use project::{
    append_log, create_project, find_pawncc_near, list_project_tree, open_project, read_text,
    resolve_pawncc, save_manifest, write_text, ProjectInfo, ProjectManifest, TreeNode,
    PROJECT_FILE,
};
use server_proc::{read_server_log, server_status, start_server, stop_server, ServerStatus};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

use std::sync::Mutex;
use crate::vulkan::renderer::VkHandle;

// Пока оставим заглушку для состояния
pub struct AppState {
    pub renderer: Mutex<Option<VkHandle>>,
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
    resource_root_dir(app).map(|p| p.join("pawno")).filter(|p| p.is_dir())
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
fn create_new_project(
    parent_dir: String,
    name: String,
    app: AppHandle,
) -> Result<ProjectInfo, String> {
    let res = resource_root_dir(&app);
    create_project(
        PathBuf::from(parent_dir).as_path(),
        &name,
        res.as_deref(),
    )
}

#[tauri::command]
fn open_existing_project(root: String) -> Result<ProjectInfo, String> {
    open_project(PathBuf::from(root).as_path())
}

#[tauri::command]
fn save_project_manifest(root: String, manifest: ProjectManifest) -> Result<(), String> {
    save_manifest(PathBuf::from(root).as_path(), &manifest)
}

#[tauri::command]
fn read_project_file(path: String) -> Result<String, String> {
    read_text(PathBuf::from(path).as_path())
}

#[tauri::command]
fn write_project_file(path: String, content: String) -> Result<(), String> {
    write_text(PathBuf::from(path).as_path(), &content)
}

#[tauri::command]
fn project_tree(root: String, max_depth: Option<u32>) -> Result<Vec<TreeNode>, String> {
    list_project_tree(PathBuf::from(root).as_path(), max_depth.unwrap_or(5))
}

#[tauri::command]
fn log_message(root: String, file: String, message: String) -> Result<(), String> {
    append_log(PathBuf::from(root).as_path(), &file, &message)
}

#[tauri::command]
fn parse_include_file(path: String) -> Result<IncFileInfo, String> {
    parse_inc_file(PathBuf::from(path).as_path())
}

#[tauri::command]
fn index_includes(dirs: Vec<String>, app: AppHandle) -> Result<IncIndex, String> {
    let mut paths: Vec<PathBuf> = dirs.into_iter().map(PathBuf::from).collect();
    if let Some(bundled) = resource_include_dir(&app) {
        paths.insert(0, bundled);
    }
    Ok(index_include_dirs(&paths))
}

#[tauri::command]
fn compile_script(
    root: String,
    source_rel: String,
    pawncc_path: String,
    include_paths: Vec<String>,
    extra_args: Vec<String>,
    app: AppHandle,
) -> Result<CompileResult, String> {
    let root_pb = PathBuf::from(&root);
    let source = if PathBuf::from(&source_rel).is_absolute() {
        PathBuf::from(&source_rel)
    } else {
        root_pb.join(&source_rel)
    };

    let mut incs: Vec<PathBuf> = include_paths
        .iter()
        .map(|p| {
            let pb = PathBuf::from(p);
            if pb.is_absolute() {
                pb
            } else {
                root_pb.join(pb)
            }
        })
        .collect();

    // always prefer project pawno/include
    let proj_inc = root_pb.join("pawno/include");
    if proj_inc.is_dir() {
        incs.insert(0, proj_inc);
    }
    if let Some(bundled) = resource_include_dir(&app) {
        incs.push(bundled);
    }
    incs.push(root_pb.join("includes"));

    let pawncc = resolve_pawncc(&root_pb, &pawncc_path);
    let result = compile_pwn(&pawncc, &source, &incs, &extra_args)?;

    let log_line = format!(
        "compile {} code={} amx={:?}",
        source.display(),
        result.exit_code,
        result.output_amx
    );
    let _ = append_log(&root_pb, "compile.log", &log_line);
    if !result.stdout.is_empty() {
        let _ = append_log(&root_pb, "compile.log", &result.stdout);
    }
    if !result.stderr.is_empty() {
        let _ = append_log(&root_pb, "compile.log", &result.stderr);
    }
    Ok(result)
}

#[tauri::command]
fn detect_pawncc(root: Option<String>) -> Vec<String> {
    find_pawncc_near(root.as_deref().map(PathBuf::from).as_deref())
}

#[tauri::command]
fn project_file_name() -> String {
    PROJECT_FILE.into()
}


#[tauri::command]
fn start_samp_server(root: String) -> Result<ServerStatus, String> {
    let root_pb = PathBuf::from(&root);
    let log = root_pb.join("logs/server.log");
    start_server(&root_pb, &log)
}

#[tauri::command]
fn stop_samp_server() -> Result<ServerStatus, String> {
    stop_server()
}

#[tauri::command]
fn get_server_status() -> ServerStatus {
    server_status()
}

#[tauri::command]
fn get_server_log(root: String, max_bytes: Option<usize>) -> Result<String, String> {
    read_server_log(
        PathBuf::from(root).join("logs/server.log").as_path(),
        max_bytes.unwrap_or(64_000),
    )
}


#[tauri::command]
fn scan_gta_sa(path: String) -> Result<gta_assets::GtaScan, String> {
    Ok(gta_assets::scan_gta_dir(std::path::Path::new(&path)))
}

#[tauri::command]
fn list_gta_img(path: String) -> Result<Vec<gta_assets::ImgEntry>, String> {
    gta_assets::list_img_entries(std::path::Path::new(&path))
}

#[tauri::command]
fn gta_asset_lists(gta_root: String, img_path: Option<String>) -> Result<gta_assets::AssetLists, String> {
    let (_s, _e, lists) = gta_assets::scan_and_list(
        std::path::Path::new(&gta_root),
        img_path.as_deref(),
    )?;
    Ok(lists)
}

#[tauri::command]
fn load_gta_dff_mesh(gta_root: String, model_name: String) -> Result<dff_parser::DffMesh, String> {
    // strip " (12345)" suffix from IDE labels
    let clean = model_name.split('(').next().unwrap_or(&model_name).trim().to_string();
    let clean = clean.trim_end_matches(".dff").to_string();
    dff_parser::load_dff_mesh(std::path::Path::new(&gta_root), &clean)
}

#[tauri::command]
fn generate_pawn_from_json(json: String) -> Result<String, String> {
    codegen_rs::generate_from_json(&json)
}

#[tauri::command]
fn open_path_native(path: String) -> Result<(), String> {
    open::that(&path).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()

        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())

        .manage(AppState {
            renderer: Mutex::new(None),
        })

        .invoke_handler(tauri::generate_handler![
            create_new_project,
            open_existing_project,
            save_project_manifest,
            read_project_file,
            write_project_file,
            project_tree,
            log_message,
            parse_include_file,
            index_includes,
            compile_script,
            detect_pawncc,
            project_file_name,
            start_samp_server,
            stop_samp_server,
            get_server_status,
            get_server_log,
            generate_pawn_from_json,
            open_path_native,
            gta_asset_lists,
            load_gta_dff_mesh,
            list_gta_img,
            scan_gta_sa,

            commands::greet,
            commands::init_vulkan,
            commands::resize_vulkan,
            commands::stop_vulkan,
            commands::vk_load_texture,
            commands::vk_spawn_object,
            commands::vk_set_visible,
            commands::vk_list_txd_rasters,
            commands::vk_apply_texture,
        ])

        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}