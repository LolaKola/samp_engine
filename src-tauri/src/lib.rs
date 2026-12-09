mod codegen_rs;
mod compile;
mod gta_assets;
mod project;
mod server_proc;

mod dff_parser;
mod inc_parser;
mod txd_parser;

mod commands;
mod vulkan;

use compile::{compile_pwn, CompileResult};
use inc_parser::{index_include_dirs, parse_inc_file, IncFileInfo, IncIndex};
use project::{
    append_log, create_project, find_pawncc_near, list_project_tree, open_project,
    read_project_text, read_text, resolve_pawncc, resolve_project_directory_path,
    resolve_project_file_path, save_manifest, write_project_text, write_text, ProjectInfo,
    ProjectManifest, TreeNode, PROJECT_FILE,
};
use server_proc::{
    read_server_log, server_metrics, server_status, start_server, stop_server, ServerMetrics,
    ServerStatus,
};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};

use crate::vulkan::renderer::VkHandle;
use std::sync::Mutex;

// Пока оставим заглушку для состояния
pub struct AppState {
    pub renderer: Mutex<Option<VkHandle>>,
    pub project_root: Mutex<Option<PathBuf>>,
}

fn set_active_project_root(state: &AppState, root: &str) -> Result<(), String> {
    let canonical = PathBuf::from(root)
        .canonicalize()
        .map_err(|e| format!("Не удалось определить папку проекта: {e}"))?;

    if !canonical.is_dir() {
        return Err("Корень проекта не является папкой".into());
    }

    let mut active = state.project_root.lock().map_err(|e| e.to_string())?;

    *active = Some(canonical);

    Ok(())
}

fn require_active_project_root(state: &AppState, requested_root: &str) -> Result<PathBuf, String> {
    let requested = PathBuf::from(requested_root)
        .canonicalize()
        .map_err(|e| format!("Некорректный путь проекта: {e}"))?;

    let active = state.project_root.lock().map_err(|e| e.to_string())?;

    let active = active
        .as_ref()
        .ok_or_else(|| "Сначала открой проект".to_string())?;

    if requested != *active {
        return Err("Доступ к другому проекту запрещён".into());
    }

    Ok(active.clone())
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
fn create_new_project(
    parent_dir: String,
    name: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectInfo, String> {
    let res = resource_root_dir(&app);
    let parent = PathBuf::from(parent_dir);

    let info = create_project(&parent, &name, res.as_deref())?;

    set_active_project_root(state.inner(), &info.root)?;

    Ok(info)
}

#[tauri::command]
fn open_existing_project(root: String, state: State<'_, AppState>) -> Result<ProjectInfo, String> {
    let info = open_project(PathBuf::from(&root).as_path())?;

    set_active_project_root(state.inner(), &info.root)?;

    Ok(info)
}

#[tauri::command]
fn save_project_manifest(
    root: String,
    manifest: ProjectManifest,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let active_root = require_active_project_root(state.inner(), &root)?;

    save_manifest(&active_root, &manifest)
}

#[tauri::command]
fn read_project_file(
    root: String,
    relative_path: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let active_root = require_active_project_root(state.inner(), &root)?;

    read_project_text(&active_root, &relative_path)
}

#[tauri::command]
fn write_project_file(
    root: String,
    relative_path: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let active_root = require_active_project_root(state.inner(), &root)?;

    write_project_text(&active_root, &relative_path, &content)
}

#[tauri::command]
fn read_external_file(path: String) -> Result<String, String> {
    read_text(PathBuf::from(path).as_path())
}

#[tauri::command]
fn write_external_file(path: String, content: String) -> Result<(), String> {
    write_text(PathBuf::from(path).as_path(), &content)
}

#[tauri::command]
fn project_tree(
    root: String,
    max_depth: Option<u32>,
    state: State<'_, AppState>,
) -> Result<Vec<TreeNode>, String> {
    let active_root = require_active_project_root(state.inner(), &root)?;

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
    let active_root = require_active_project_root(state.inner(), &root)?;

    append_log(&active_root, &file, &message)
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
    state: State<'_, AppState>,
) -> Result<CompileResult, String> {
    // Проверяем, что запрошен именно открытый проект.
    let root_pb = require_active_project_root(state.inner(), &root)?;

    // Исходник обязан находиться внутри проекта.
    let source = resolve_project_file_path(&root_pb, &source_rel, false)?;

    // Проверяем будущий путь результата компиляции.
    let output_rel = PathBuf::from(&source_rel).with_extension("amx");

    let output_rel = output_rel
        .to_str()
        .ok_or_else(|| "Некорректный путь выходного AMX".to_string())?;

    let _output = resolve_project_file_path(&root_pb, output_rel, true)?;

    // Формируем разрешённые include-каталоги.
    // Абсолютные пути, ../ и символические ссылки запрещены.
    let mut incs: Vec<PathBuf> = Vec::new();

    let mut requested_includes = vec!["pawno/include".to_string()];

    requested_includes.extend(include_paths);
    requested_includes.push("includes".to_string());

    for relative in requested_includes {
        let path = resolve_project_directory_path(&root_pb, &relative, true)?;

        // Несуществующие конечные каталоги пропускаем.
        if path.is_dir() && !incs.contains(&path) {
            incs.push(path);
        }
    }

    // Подключаем встроенные include приложения.
    if let Some(bundled) = resource_include_dir(&app) {
        let bundled = bundled
            .canonicalize()
            .map_err(|e| format!("Ошибка bundled includes: {e}"))?;

        if !bundled.is_dir() {
            return Err("Bundled include path не является папкой".into());
        }

        if !incs.contains(&bundled) {
            incs.push(bundled);
        }
    }

    // Проверяем путь к компилятору.
    // Относительный путь должен разрешаться внутри проекта.
    let requested_pawncc = PathBuf::from(&pawncc_path);
    let pawncc_candidate = resolve_pawncc(&root_pb, &pawncc_path);

    let pawncc = pawncc_candidate
        .canonicalize()
        .map_err(|e| format!("Не удалось найти pawncc: {e}"))?;

    if !requested_pawncc.is_absolute() && !pawncc.starts_with(&root_pb) {
        return Err("Относительный путь pawncc должен находиться внутри проекта".into());
    }

    if !pawncc.is_file() {
        return Err(format!("Файл pawncc не найден: {}", pawncc.display()));
    }

    let result = compile_pwn(&pawncc, &source, &incs, &extra_args)?;

    // Записываем результат в журнал проекта.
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
fn start_samp_server(root: String, state: State<'_, AppState>) -> Result<ServerStatus, String> {
    let active_root = require_active_project_root(state.inner(), &root)?;

    start_server(&active_root)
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
fn get_server_metrics() -> ServerMetrics {
    server_metrics()
}

#[tauri::command]
fn get_server_log(
    root: String,
    max_bytes: Option<usize>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let active_root = require_active_project_root(state.inner(), &root)?;

    read_server_log(&active_root, max_bytes.unwrap_or(64_000))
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
fn gta_asset_lists(
    gta_root: String,
    img_path: Option<String>,
) -> Result<gta_assets::AssetLists, String> {
    let (_s, _e, lists) =
        gta_assets::scan_and_list(std::path::Path::new(&gta_root), img_path.as_deref())?;
    Ok(lists)
}

#[tauri::command]
fn load_gta_dff_mesh(gta_root: String, model_name: String) -> Result<dff_parser::DffMesh, String> {
    // strip " (12345)" suffix from IDE labels
    let clean = model_name
        .split('(')
        .next()
        .unwrap_or(&model_name)
        .trim()
        .to_string();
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
            project_root: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            create_new_project,
            open_existing_project,
            save_project_manifest,
            read_project_file,
            read_external_file,
            write_external_file,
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
            get_server_metrics,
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
