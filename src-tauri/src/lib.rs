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

use visual::validator::{
    validate_visual_graph_content, validate_visual_graph_target, MAX_VISUAL_GRAPH_BYTES,
};

use compile::{compile_pwn, CompileResult};
use inc_parser::{index_include_dirs, parse_inc_file, IncFileInfo, IncIndex};
use project::{
    append_log, create_project, find_pawncc_near, list_project_tree, open_project,
    read_project_text, resolve_pawncc, resolve_project_directory_path, resolve_project_file_path,
    save_manifest, write_project_text, ProjectInfo, ProjectManifest, TreeNode, PROJECT_FILE,
};
use server_proc::{
    read_server_log, server_metrics, server_status, start_server, stop_server, ServerMetrics,
    ServerStatus,
};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::vulkan::renderer;
use crate::vulkan::renderer::VkHandle;
use std::sync::Mutex;

const MAX_VISUAL_GRAPH_NODES: usize = 20_000;
const MAX_VISUAL_GRAPH_CONNECTIONS: usize = 40_000;
const MAX_VISUAL_GRAPH_FUNCTIONS: usize = 256;
const MAX_VISUAL_GRAPH_VARIABLES: usize = 4_096;
const MAX_VISUAL_GRAPH_PINS: usize = 256;
const MAX_VISUAL_GRAPH_STRING_BYTES: usize = 4_096;
const MAX_VISUAL_GRAPH_ID_BYTES: usize = 128;

pub struct AppState {
    pub renderer: Mutex<Option<VkHandle>>,
    project_root: Mutex<Option<PathBuf>>,
    project_lifecycle: Mutex<()>,
}

impl AppState {
    /// Устанавливает активный проект.
    /// Сохраняет только канонический путь существующей директории.
    fn set_active_project_root(&self, root: &str) -> Result<(), String> {
        let canonical = PathBuf::from(root)
            .canonicalize()
            .map_err(|e| format!("Не удалось определить папку проекта: {e}"))?;

        if !canonical.is_dir() {
            return Err("Корень проекта не является папкой".into());
        }

        let mut active = self.project_root.lock().map_err(|e| e.to_string())?;

        *active = Some(canonical);

        Ok(())
    }

    /// Проверяет, что команда обращается именно к активному проекту.
    fn require_active_project_root(&self, requested_root: &str) -> Result<PathBuf, String> {
        let requested = PathBuf::from(requested_root)
            .canonicalize()
            .map_err(|e| format!("Некорректный путь проекта: {e}"))?;

        let active = self.project_root.lock().map_err(|e| e.to_string())?;

        let active = active
            .as_ref()
            .ok_or_else(|| "Сначала открой проект".to_string())?;

        if requested != *active {
            return Err("Доступ к другому проекту запрещён".into());
        }

        Ok(active.clone())
    }

    /// Закрывает активный проект.
    fn clear_active_project_root(&self) -> Result<(), String> {
        let mut active = self.project_root.lock().map_err(|e| e.to_string())?;

        *active = None;

        Ok(())
    }

    /// Возвращает корень активного проекта.
    fn active_project_root(&self) -> Result<Option<PathBuf>, String> {
        let active = self.project_root.lock().map_err(|e| e.to_string())?;

        Ok(active.clone())
    }
}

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

/// Запрещает переключение проекта при работающем SA-MP сервере.
fn ensure_server_stopped() -> Result<(), String> {
    if server_status().running {
        return Err(
            "Сначала остановите SA-MP сервер, прежде чем закрывать или переключать проект".into(),
        );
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
fn create_new_project(
    parent_dir: String,
    name: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectInfo, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    ensure_server_stopped()?;

    let res = resource_root_dir(&app);
    let parent = PathBuf::from(parent_dir);

    let info = create_project(&parent, &name, res.as_deref())?;

    state.inner().set_active_project_root(&info.root)?;

    Ok(info)
}

#[tauri::command]
fn open_existing_project(root: String, state: State<'_, AppState>) -> Result<ProjectInfo, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    ensure_server_stopped()?;

    let info = open_project(PathBuf::from(&root).as_path())?;

    state.inner().set_active_project_root(&info.root)?;

    Ok(info)
}

/// Возвращает путь активного проекта или None, если проект не открыт.
#[tauri::command]
fn get_active_project(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let root = state.inner().active_project_root()?;

    Ok(root.map(|path| path.to_string_lossy().into_owned()))
}

/// Закрывает активный проект.
#[tauri::command]
fn close_active_project(state: State<'_, AppState>) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    ensure_server_stopped()?;

    state.inner().clear_active_project_root()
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
async fn read_external_graph(app: AppHandle) -> Result<Option<String>, String> {
    let Some(selected) = app
        .dialog()
        .file()
        .set_title("Открыть визуальный граф")
        .add_filter("Visual Graph", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };

    let path = selected
        .into_path()
        .map_err(|e| format!("Некорректный путь файла: {e}"))?;

    validate_visual_graph_target(&path, false)?;

    let file =
        std::fs::File::open(&path).map_err(|e| format!("Не удалось открыть JSON-граф: {e}"))?;

    let metadata = file.metadata().map_err(|e| e.to_string())?;

    if !metadata.is_file() || metadata.len() > MAX_VISUAL_GRAPH_BYTES as u64 {
        return Err("Недопустимый размер JSON-графа".into());
    }

    use std::io::Read;

    let mut bytes = Vec::with_capacity(metadata.len() as usize);

    file.take(MAX_VISUAL_GRAPH_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения JSON-графа: {e}"))?;

    if bytes.len() > MAX_VISUAL_GRAPH_BYTES {
        return Err("Размер визуального графа превышает 8 MiB".into());
    }

    let content =
        String::from_utf8(bytes).map_err(|e| format!("JSON-граф не является UTF-8: {e}"))?;

    validate_visual_graph_content(&content)?;

    Ok(Some(content))
}

#[tauri::command]
async fn write_external_graph(
    app: AppHandle,
    content: String,
    default_name: String,
) -> Result<bool, String> {
    validate_visual_graph_content(&content)?;

    let file_name = Path::new(&default_name)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("graph.json");

    let mut default_file_name = PathBuf::from(file_name);
    default_file_name.set_extension("json");

    let Some(default_file_name) = default_file_name.file_name() else {
        return Err("Некорректное имя JSON-графа".into());
    };

    let Some(selected) = app
        .dialog()
        .file()
        .set_title("Сохранить визуальный граф")
        .set_file_name(default_file_name.to_string_lossy())
        .add_filter("Visual Graph", &["json"])
        .blocking_save_file()
    else {
        return Ok(false);
    };

    let mut path = selected
        .into_path()
        .map_err(|e| format!("Некорректный путь файла: {e}"))?;

    if path.extension().is_none() {
        path.set_extension("json");
    }

    validate_visual_graph_target(&path, true)?;

    let parent = path
        .parent()
        .ok_or_else(|| "Не удалось определить папку сохранения".to_string())?;

    let parent_metadata = std::fs::metadata(parent)
        .map_err(|e| format!("Не удалось проверить папку сохранения: {e}"))?;

    if !parent_metadata.is_dir() {
        return Err("Папка сохранения недоступна".into());
    }

    std::fs::write(&path, content).map_err(|e| format!("Не удалось сохранить JSON-граф: {e}"))?;

    Ok(true)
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
fn parse_include_file(path: String, state: State<'_, AppState>) -> Result<IncFileInfo, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state
        .inner()
        .active_project_root()?
        .ok_or_else(|| "Сначала открой проект".to_string())?;

    let path =
        filesystem::resolve_absolute_file_path(&active_root, PathBuf::from(path).as_path(), false)?;

    if !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("inc"))
    {
        return Err("Ожидается файл с расширением .inc".into());
    }

    parse_inc_file(&path)
}

#[tauri::command]
fn index_includes(
    dirs: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<IncIndex, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().active_project_root()?;
    let mut paths: Vec<PathBuf> = Vec::new();

    for dir in dirs {
        let root = active_root
            .as_ref()
            .ok_or_else(|| "Сначала открой проект".to_string())?;

        let path =
            filesystem::resolve_absolute_directory_path(root, PathBuf::from(dir).as_path(), true)?;

        if path.is_dir() && !paths.contains(&path) {
            paths.push(path);
        }
    }

    // Встроенные include приложения не принадлежат проекту,
    // поэтому добавляем их отдельно.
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
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    // Проверяем, что запрошен именно открытый проект.
    let root_pb = state.inner().require_active_project_root(&root)?;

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
fn detect_pawncc(root: Option<String>, state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state
        .inner()
        .active_project_root()?
        .ok_or_else(|| "Сначала открой проект".to_string())?;

    if let Some(root) = root {
        state.inner().require_active_project_root(&root)?;
    }

    Ok(find_pawncc_near(Some(&active_root)))
}

#[tauri::command]
fn project_file_name() -> String {
    PROJECT_FILE.into()
}

#[tauri::command]
fn start_samp_server(root: String, state: State<'_, AppState>) -> Result<ServerStatus, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    start_server(&active_root)
}

#[tauri::command]
fn stop_samp_server(state: State<'_, AppState>) -> Result<ServerStatus, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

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
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    read_server_log(&active_root, max_bytes.unwrap_or(64_000))
}

#[tauri::command]
fn scan_gta_sa(path: String) -> Result<gta_assets::GtaScan, String> {
    gta_assets::scan_gta_dir(std::path::Path::new(&path))
}

#[tauri::command]
fn list_gta_img(gta_root: String, path: String) -> Result<Vec<gta_assets::ImgEntry>, String> {
    let img_path = gta_assets::resolve_img_path_in_root(std::path::Path::new(&gta_root), &path)?;

    gta_assets::list_img_entries(&img_path)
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
async fn scan_asset_catalog(
    gta_root: String,
    project_root: Option<String>,
    app: AppHandle,
) -> Result<asset_browser::AssetCatalog, String> {
    let mut additional_roots = Vec::with_capacity(2);

    if let Some(project_root) = project_root.filter(|path| !path.trim().is_empty()) {
        additional_roots.push((PathBuf::from(project_root), "Проект".to_string()));
    }

    if let Some(resources_root) = resource_root_dir(&app) {
        additional_roots.push((resources_root, "Samp Engine".to_string()));
    }

    tauri::async_runtime::spawn_blocking(move || {
        asset_browser::scan_gta_assets_with_sources(Path::new(&gta_root), additional_roots)
    })
    .await
    .map_err(|error| format!("Не удалось выполнить индексацию ресурсов: {error}"))?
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
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            renderer: Mutex::new(None),
            project_root: Mutex::new(None),
            project_lifecycle: Mutex::new(()),
        })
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
            create_new_project,
            open_existing_project,
            get_active_project,
            close_active_project,
            save_project_manifest,
            read_project_file,
            read_external_graph,
            write_external_graph,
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
            scan_asset_catalog,
            load_gta_dff_mesh,
            list_gta_img,
            scan_gta_sa,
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
    use std::sync::Mutex;

    fn create_state() -> AppState {
        AppState {
            renderer: Mutex::new(None),
            project_root: Mutex::new(None),
            project_lifecycle: Mutex::new(()),
        }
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
