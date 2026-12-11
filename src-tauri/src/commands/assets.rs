use std::path::Path;

use tauri::AppHandle;

use crate::{asset_browser, dff_parser, gta_assets, resource_root_dir};

/// Сканирует установленную GTA San Andreas.
#[tauri::command]
pub fn scan_gta_sa(path: String) -> Result<gta_assets::GtaScan, String> {
    gta_assets::scan_gta_dir(Path::new(&path))
}

/// Получает список файлов IMG-архива.
#[tauri::command]
pub fn list_gta_img(gta_root: String, path: String) -> Result<Vec<gta_assets::ImgEntry>, String> {
    let img_path = gta_assets::resolve_img_path_in_root(Path::new(&gta_root), &path)?;

    gta_assets::list_img_entries(&img_path)
}

/// Получает списки ресурсов GTA San Andreas.
#[tauri::command]
pub fn gta_asset_lists(
    gta_root: String,
    img_path: Option<String>,
) -> Result<gta_assets::AssetLists, String> {
    let (_s, _e, lists) = gta_assets::scan_and_list(Path::new(&gta_root), img_path.as_deref())?;

    Ok(lists)
}

/// Индексирует ресурсы GTA, проекта и Samp Engine.
#[tauri::command]
pub async fn scan_asset_catalog(
    gta_root: String,
    project_root: Option<String>,
    app: AppHandle,
) -> Result<asset_browser::AssetCatalog, String> {
    let mut additional_roots = Vec::with_capacity(2);

    if let Some(project_root) = project_root.filter(|path| !path.trim().is_empty()) {
        additional_roots.push((Path::new(&project_root).to_path_buf(), "Проект".to_string()));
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

/// Загружает геометрию DFF-модели.
#[tauri::command]
pub fn load_gta_dff_mesh(
    gta_root: String,
    model_name: String,
) -> Result<dff_parser::DffMesh, String> {
    // Удаляем суффикс " (12345)", используемый в IDE labels.
    let clean = model_name
        .split('(')
        .next()
        .unwrap_or(&model_name)
        .trim()
        .to_string();

    let clean = clean.trim_end_matches(".dff").to_string();

    dff_parser::load_dff_mesh(Path::new(&gta_root), &clean)
}
