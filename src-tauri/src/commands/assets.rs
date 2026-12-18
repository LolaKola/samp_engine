use bincode::Options;
use std::path::Path;

use tauri::{AppHandle, State};

use crate::jobs::{BackgroundJobKind, BackgroundJobScope};
use crate::{asset_browser, dff_parser, gta_assets, resource_root_dir, AppState};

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
    state: State<'_, AppState>,
) -> Result<gta_assets::AssetLists, String> {
    let gta_path = Path::new(&gta_root);
    let project_root = state.inner().active_project_root()?;
    if let Some(root) = project_root.as_deref() {
        // Asset Browser может запрашивать список до запуска Vulkan Renderer.
        crate::asset_cache::configure_project_cache(Some(root))?;
    }

    let canonical_gta = gta_path.canonicalize().map_err(|error| format!("Некорректный путь GTA: {error}"))?;
    let fingerprint = gta_assets::asset_catalog_fingerprint(&canonical_gta);
    let key = format!(
        "asset-lists-v1:{}:{}:{}",
        canonical_gta.to_string_lossy().to_ascii_lowercase(),
        fingerprint,
        img_path.as_deref().unwrap_or_default().to_ascii_lowercase()
    );

    const CATALOG_BUDGET: u64 = 128 * 1024 * 1024;
    if let Some(bytes) = crate::asset_cache::read_disk_cache("catalog", &key, CATALOG_BUDGET) {
        use bincode::Options;
        if let Ok(lists) = bincode::DefaultOptions::new()
            .with_limit(CATALOG_BUDGET)
            .deserialize::<gta_assets::AssetLists>(&bytes)
        {
            return Ok(lists);
        }
    }

    let (_scan, _entries, lists) = gta_assets::scan_and_list(&canonical_gta, img_path.as_deref())?;
    if let Ok(bytes) = bincode::DefaultOptions::new()
        .with_limit(CATALOG_BUDGET)
        .serialize(&lists)
    {
        crate::asset_cache::write_disk_cache("catalog", &key, &bytes, CATALOG_BUDGET as usize);
    }

    Ok(lists)
}

/// Индексирует ресурсы GTA, проекта и Samp Engine.
#[tauri::command]
pub async fn scan_asset_catalog(
    gta_root: String,
    project_root: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<asset_browser::AssetCatalog, String> {
    if state.inner().shutdown_request_pending() {
        return Err("Приложение завершает работу: сканирование запрещено".to_string());
    }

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

/// Запускает индексацию Asset Browser в общем Job System.
#[tauri::command]
pub fn start_asset_catalog_scan(
    gta_root: String,
    project_root: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let gta_path = Path::new(&gta_root).to_path_buf();
    let mut additional_roots = Vec::with_capacity(2);

    let has_project_root = project_root
        .as_ref()
        .is_some_and(|path| !path.trim().is_empty());

    if let Some(project_root) = project_root
        .as_deref()
        .filter(|path| !path.trim().is_empty())
    {
        additional_roots.push((Path::new(project_root).to_path_buf(), "Проект".to_string()));
    }

    if let Some(resources_root) = resource_root_dir(&app) {
        additional_roots.push((resources_root, "Samp Engine".to_string()));
    }

    let scope = if has_project_root {
        BackgroundJobScope::Project
    } else {
        BackgroundJobScope::Application
    };

    if state.inner().shutdown_request_pending() {
        return Err("Приложение завершает работу: новое сканирование запрещено".to_string());
    }

    // Для проектного каталога сериализуем проверку сессии с переходами проекта.
    let _lifecycle = if has_project_root {
        Some(
            state
                .inner()
                .project_lifecycle
                .lock()
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };

    let session_id = if let Some(project_root) = project_root
        .as_deref()
        .filter(|path| !path.trim().is_empty())
    {
        state.inner().require_active_project_root(project_root)?;
        state.inner().project_session_snapshot()?.id
    } else {
        None
    };

    state.inner().jobs.spawn(
        app,
        BackgroundJobKind::AssetCatalogScan,
        scope,
        session_id,
        move |context| {
            context.report_progress(
                "scanning",
                "Сканирование GTA, проекта и встроенных ресурсов",
                Some(0),
                None,
            );
            context.checkpoint()?;

            let catalog = asset_browser::scan_gta_assets_with_callbacks_and_cancel(
                &gta_path,
                additional_roots,
                || context.is_cancelled(),
                |scanned, found| {
                    context.report_progress(
                        "scanning",
                        format!("Обработано записей: {scanned}; найдено ресурсов: {found}"),
                        Some(scanned as u64),
                        None,
                    );
                },
            )?;

            context.checkpoint()?;
            context.report_progress(
                "catalog_ready",
                "Каталог ресурсов подготовлен",
                Some(1),
                Some(1),
            );

            serde_json::to_value(catalog)
                .map_err(|error| format!("Не удалось сериализовать Asset Catalog: {error}"))
        },
    )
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
