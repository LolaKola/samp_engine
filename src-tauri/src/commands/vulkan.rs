use crate::vulkan::camera::create_child;
use crate::vulkan::camera::SharedCam;
use crate::vulkan::renderer::{self, AssetPreviewRequest, RendererRuntimeSnapshot, RendererStatus};
use crate::vulkan::scene::{SceneId, SceneObjectSpec};
use crate::AppState;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;
use tauri::{Emitter, Manager, Window};

use crate::asset_cache;
use crate::dff_parser;
use crate::txd_parser;

/// Разрешает только существующий каталог GTA San Andreas.
fn resolve_gta_root(raw_path: &str) -> Result<String, String> {
    if raw_path.trim().is_empty() {
        return Err("Не указан путь к GTA San Andreas".to_string());
    }

    let canonical = Path::new(raw_path)
        .canonicalize()
        .map_err(|error| format!("Некорректный путь GTA San Andreas: {error}"))?;

    if !canonical.is_dir() {
        return Err("Путь GTA San Andreas не является директорией".to_string());
    }

    Ok(canonical.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn vk_replace_scene(window: Window, mut objects: Vec<SceneObjectSpec>) -> Result<(), String> {
    const MAX_SCENE_OBJECTS: usize = 256;

    if objects.len() > MAX_SCENE_OBJECTS {
        return Err(format!(
            "Превышен лимит объектов сцены: {MAX_SCENE_OBJECTS}"
        ));
    }

    let mut ids = HashSet::with_capacity(objects.len());

    for object in &mut objects {
        if object.id.trim().is_empty()
            || object.id.len() > 128
            || object.id.chars().any(char::is_control)
        {
            return Err("Недопустимый ID объекта сцены".into());
        }

        if !ids.insert(object.id.clone()) {
            return Err(format!("Повторяющийся ID объекта: {}", object.id));
        }

        dff_parser::validate_dff_name(&object.model)?;

        if object.gta_root.trim().is_empty() {
            return Err("Не указан путь GTA SA для объекта".into());
        }

        object.gta_root = resolve_gta_root(&object.gta_root)?;

        if !object.position.iter().all(|value| value.is_finite())
            || !object.rotation_deg.iter().all(|value| value.is_finite())
        {
            return Err(format!("Некорректная трансформация объекта {}", object.id));
        }

        if !object.scale.is_finite() || !(0.001..=1000.0).contains(&object.scale) {
            return Err(format!("Недопустимый масштаб объекта {}", object.id));
        }
    }

    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|error| error.to_string())?;

    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan Editor не запущен".to_string())?;

    renderer::replace_scene(vk, objects)
}

#[tauri::command]
/// Добавляет пакет world geometry в потоковую Vulkan Scene.
pub fn vk_append_scene(
    window: Window,
    mut objects: Vec<SceneObjectSpec>,
    clear_existing: bool,
) -> Result<(), String> {
    const MAX_SCENE_OBJECTS: usize = 256;
    if objects.len() > MAX_SCENE_OBJECTS {
        return Err(format!("Превышен лимит объектов append-пакета: {MAX_SCENE_OBJECTS}"));
    }

    let mut ids = HashSet::with_capacity(objects.len());
    for object in &mut objects {
        if object.id.trim().is_empty()
            || object.id.len() > 128
            || object.id.chars().any(char::is_control)
        {
            return Err("Недопустимый ID объекта сцены".into());
        }
        if !ids.insert(object.id.clone()) {
            return Err(format!("Повторяющийся ID объекта: {}", object.id));
        }
        dff_parser::validate_dff_name(&object.model)?;
        if object.gta_root.trim().is_empty() {
            return Err("Не указан путь GTA SA для объекта".into());
        }
        object.gta_root = resolve_gta_root(&object.gta_root)?;
        if !object.position.iter().all(|value| value.is_finite())
            || !object.rotation_deg.iter().all(|value| value.is_finite())
        {
            return Err(format!("Некорректная трансформация объекта {}", object.id));
        }
        if !object.scale.is_finite() || !(0.001..=1000.0).contains(&object.scale) {
            return Err(format!("Недопустимый масштаб объекта {}", object.id));
        }
        if !object.world_geometry {
            return Err("AppendScene предназначена только для world geometry".into());
        }
    }

    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|error| error.to_string())?;
    let vk = guard.as_ref().ok_or_else(|| "Vulkan Editor не запущен".to_string())?;
    renderer::append_scene(vk, objects, clear_existing)
}

#[tauri::command]
/// Обновляет выделение Vulkan Renderer без пересоздания сцены.
pub fn vk_set_selection(window: Window, ids: Vec<String>, active_id: Option<String>) -> Result<(), String> {
    let state = window.state::<AppState>();
    let renderer_guard = state.renderer.lock().map_err(|error| error.to_string())?;
    let vk = renderer_guard.as_ref().ok_or("Vulkan Renderer не запущен")?;
    renderer::set_selection(vk, ids, active_id)
}

#[tauri::command]
/// Переключает режим Move/Rotate/Scale Gizmo в Vulkan render thread.
pub fn vk_set_gizmo_mode(window: Window, mode: String) -> Result<(), String> {
    let mode = match mode.as_str() {
        "hidden" => renderer::GizmoMode::Hidden,
        "move" => renderer::GizmoMode::Move,
        "rotate" => renderer::GizmoMode::Rotate,
        "scale" => renderer::GizmoMode::Scale,
        _ => return Err(format!("Неизвестный режим Transform Gizmo: {mode}")),
    };
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|error| error.to_string())?;
    let vk = guard.as_ref().ok_or("Vulkan Renderer не запущен")?;
    renderer::set_gizmo_mode(vk, mode)
}

#[tauri::command]
/// Передаёт настройки Shift-привязки в Vulkan render thread.
pub fn vk_set_gizmo_snap_settings(
    window: Window,
    enabled: bool,
    move_step: f32,
    rotate_step_degrees: f32,
    scale_step: f32,
) -> Result<(), String> {
    let state = window.state::<AppState>();
    let renderer_guard = state.renderer.lock().map_err(|error| error.to_string())?;
    let vk = renderer_guard.as_ref().ok_or("Vulkan Renderer не запущен")?;
    renderer::set_gizmo_snap_settings(
        vk,
        enabled,
        move_step,
        rotate_step_degrees,
        scale_step,
    )
}

#[tauri::command]
/// Передаёт Renderer список заблокированных объектов без перезагрузки DFF.
pub fn vk_set_locked_objects(window: Window, ids: Vec<String>) -> Result<(), String> {
    const MAX_SCENE_OBJECTS: usize = 256;
    if ids.len() > MAX_SCENE_OBJECTS {
        return Err(format!("Превышен лимит заблокированных объектов: {MAX_SCENE_OBJECTS}"));
    }

    let state = window.state::<AppState>();
    let renderer_guard = state.renderer.lock().map_err(|error| error.to_string())?;
    let vk = renderer_guard.as_ref().ok_or("Vulkan Renderer не запущен")?;
    renderer::set_locked_objects(vk, ids)
}

#[tauri::command]
/// Наводит камеру Vulkan на центр загруженной карты.
pub fn vk_focus_camera(window: Window, target: [f32; 3], distance: f32) -> Result<(), String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|error| error.to_string())?;
    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan Renderer не запущен".to_string())?;
    renderer::focus_camera(vk, target, distance)
}

#[tauri::command]
pub fn vk_reset_camera(window: Window) -> Result<(), String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|error| error.to_string())?;

    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan Renderer не запущен".to_string())?;

    renderer::reset_camera(vk)
}

#[tauri::command]
pub fn vk_list_txd_rasters(
    gta_root: String,
    txd: String,
) -> Result<Vec<serde_json::Value>, String> {
    txd_parser::validate_txd_name(&txd)?;
    let gta_root = resolve_gta_root(&gta_root)?;

    match txd_parser::load_txd_rasters(&gta_root, &txd) {
        Ok(rasters) => Ok(rasters
            .iter()
            .map(|r| {
                serde_json::json!({
                    "name": r.name,
                    "width": r.width,
                    "height": r.height
                })
            })
            .collect()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub fn vk_apply_texture(
    window: Window,
    gta_root: String,
    txd: String,
    raster_name: String,
) -> Result<(), String> {
    txd_parser::validate_txd_name(&txd)?;

    if raster_name.is_empty()
        || raster_name.len() > 128
        || raster_name.contains(':')
        || raster_name.chars().any(char::is_control)
    {
        return Err("Недопустимое имя растра".into());
    }

    let gta_root = resolve_gta_root(&gta_root)?;
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;

    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan Editor не запущен".to_string())?;

    if vk.scene != SceneId::Editor {
        return Err("Эта команда доступна только в режиме Editor".into());
    }

    renderer::load_texture(vk, gta_root, format!("{txd}:{raster_name}"))
}

/// Возвращает состояние Renderer и метрики bounded command queue.
#[tauri::command]
pub fn get_vulkan_renderer_status(
    window: Window,
) -> Result<Option<RendererRuntimeSnapshot>, String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|error| error.to_string())?;

    Ok(guard.as_ref().map(renderer::runtime_snapshot))
}

/// Create HWND on the UI thread, start Vulkan render thread.
fn init_vulkan_for_scene(
    window: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scene_id: SceneId,
) -> Result<String, String> {
    let state = window.state::<AppState>();

    // Постоянный кеш привязан к активному проекту, а не к каталогу GTA SA.
    let project_root = state.active_project_root()?;
    asset_cache::configure_project_cache(project_root.as_deref())?;

    // Гарантируем, что одновременно существует только один Renderer.
    let mut renderer_guard = state.renderer.lock().map_err(|e| e.to_string())?;

    if let Some(active) = renderer_guard.as_ref() {
        let status = renderer::runtime_snapshot(active).status;

        if active.scene == scene_id
            && matches!(status, RendererStatus::Starting | RendererStatus::Running)
        {
            renderer::resize(active, x, y, w.max(1), h.max(1));
            renderer::set_visible(active, true);

            return Ok(format!("Vulkan {scene_id:?} уже запущен (resize)"));
        }
    }

    // При переключении режима сначала останавливаем предыдущий Renderer.
    if let Some(previous) = renderer_guard.take() {
        renderer::stop(previous).map_err(|error| format!("{error:#}"))?;
    }

    let parent = match window.window_handle().map_err(|e| e.to_string())?.as_raw() {
        RawWindowHandle::Win32(h) => h.hwnd.get() as isize,
        _ => return Err("Только Windows".into()),
    };

    let (tx, rx) = mpsc::channel::<Result<(isize, SharedCam), String>>();

    let ww = w.max(1);
    let hh = h.max(1);

    window
        .run_on_main_thread(move || {
            let res = unsafe { create_child(parent, x, y, ww, hh) }
                .map(|(h, cam)| (h.0 as isize, cam))
                .map_err(|e| e.to_string());

            let _ = tx.send(res);
        })
        .map_err(|e| format!("run_on_main_thread: {e}"))?;

    let (hwnd, cam) = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "timeout: CreateWindow на main thread (5s)".to_string())?
        .map_err(|e| format!("CreateWindow: {e}"))?;

    let on_pick: Option<renderer::PickCallback> = if scene_id == SceneId::Editor {
        let event_window = window.clone();
        Some(std::sync::Arc::new(move |object_id, additive| {
            #[derive(Clone, serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct PickedObjectEvent {
                object_id: Option<String>,
                additive: bool,
            }

            if let Err(error) = event_window.emit(
                "map-editor-object-picked",
                PickedObjectEvent { object_id, additive },
            ) {
                eprintln!("[map-editor] не удалось отправить событие выбора: {error}");
            }
        }))
    } else {
        None
    };

    let on_gizmo_drag: Option<renderer::GizmoDragCallback> = if scene_id == SceneId::Editor {
        let event_window = window.clone();
        Some(std::sync::Arc::new(move |object_id, delta| {
            #[derive(Clone, serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct GizmoTranslatedEvent { object_id: String, delta: [f32; 3] }
            if let Err(error) = event_window.emit(
                "map-editor-gizmo-translated",
                GizmoTranslatedEvent { object_id, delta },
            ) {
                eprintln!("[map-editor] не удалось отправить перемещение Gizmo: {error}");
            }
        }))
    } else { None };

    let on_gizmo_rotate: Option<renderer::GizmoRotateCallback> = if scene_id == SceneId::Editor {
        let event_window = window.clone();
        Some(std::sync::Arc::new(move |object_id, axis, angle_radians| {
            #[derive(Clone, serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct GizmoRotatedEvent {
                object_id: String,
                axis: [f32; 3],
                angle_radians: f32,
            }

            if let Err(error) = event_window.emit(
                "map-editor-gizmo-rotated",
                GizmoRotatedEvent { object_id, axis, angle_radians },
            ) {
                eprintln!("[map-editor] не удалось отправить вращение Gizmo: {error}");
            }
        }))
    } else {
        None
    };

    let on_gizmo_scale: Option<renderer::GizmoScaleCallback> = if scene_id == SceneId::Editor {
        let event_window = window.clone();
        Some(std::sync::Arc::new(move |object_id, factor| {
            #[derive(Clone, serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct GizmoScaledEvent {
                object_id: String,
                factor: f32,
            }

            if let Err(error) = event_window.emit(
                "map-editor-gizmo-scaled",
                GizmoScaledEvent { object_id, factor },
            ) {
                eprintln!("[map-editor] не удалось отправить масштабирование Gizmo: {error}");
            }
        }))
    } else {
        None
    };

    let on_gizmo_preview: Option<renderer::GizmoPreviewCallback> = if scene_id == SceneId::Editor {
        let event_window = window.clone();
        Some(std::sync::Arc::new(move |preview| {
            if let Err(error) = event_window.emit("map-editor-gizmo-preview", preview) {
                eprintln!("[map-editor] не удалось отправить preview трансформации: {error}");
            }
        }))
    } else {
        None
    };

    let handle = renderer::start_on_hwnd(
        hwnd,
        cam,
        scene_id,
        on_pick,
        on_gizmo_drag,
        on_gizmo_rotate,
        on_gizmo_scale,
        on_gizmo_preview,
    )
    .map_err(|e| e.to_string())?;

    *renderer_guard = Some(handle);

    Ok(format!(
        "Vulkan {scene_id:?} ON · HWND={hwnd:#x} · {ww}x{hh}"
    ))
}

#[tauri::command]
pub fn init_vulkan(window: Window, x: i32, y: i32, w: i32, h: i32) -> Result<String, String> {
    init_vulkan_for_scene(window, x, y, w, h, SceneId::Editor)
}

#[tauri::command]
pub fn init_asset_preview(
    window: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> Result<String, String> {
    init_vulkan_for_scene(window, x, y, w, h, SceneId::AssetPreview)
}

/// Запрос в рендер-поток: загрузить текстуру из TXD
#[tauri::command]
pub fn vk_load_texture(window: Window, gta_root: String, txd: String) -> Result<(), String> {
    txd_parser::validate_txd_name(&txd)?;

    let gta_root = resolve_gta_root(&gta_root)?;
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;

    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan Editor не запущен".to_string())?;

    renderer::load_texture(vk, gta_root, txd)
}

/// Спавн DFF-модели в Vulkan-сцену
#[tauri::command]
pub fn vk_spawn_object(
    window: Window,
    gta_root: String,
    model: String,
    x: f32,
    y: f32,
    z: f32,
) -> Result<(), String> {
    dff_parser::validate_dff_name(&model)?;
    let gta_root = resolve_gta_root(&gta_root)?;
    let position = [x, y, z];

    if !position.iter().all(|value| value.is_finite()) {
        return Err("Координаты DFF должны быть конечными числами".into());
    }

    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;

    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan Editor не запущен".to_string())?;

    renderer::spawn_object(vk, gta_root, model, position)
}

/// Загрузить DFF в изолированную сцену AssetPreview.
#[tauri::command]
pub fn vk_preview_object(
    window: Window,
    gta_root: String,
    model: String,
    txd_name: Option<String>,
) -> Result<(), String> {
    if gta_root.trim().is_empty() {
        return Err("Не указан путь к GTA SA".into());
    }

    dff_parser::validate_dff_name(&model)?;
    let gta_root = resolve_gta_root(&gta_root)?;

    let txd_name = txd_name.filter(|name| !name.trim().is_empty());

    if let Some(name) = txd_name.as_deref() {
        txd_parser::validate_txd_name(name)?;
    }

    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;

    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan AssetPreview не запущен".to_string())?;

    if vk.scene != SceneId::AssetPreview {
        return Err("Renderer работает не в режиме AssetPreview".into());
    }

    renderer::preview_asset(
        vk,
        AssetPreviewRequest::Load {
            gta_root,
            model,
            txd_name,
        },
    )
}

/// Очистить изолированную сцену AssetPreview.
#[tauri::command]
pub fn vk_clear_asset_preview(window: Window) -> Result<(), String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;

    let vk = guard
        .as_ref()
        .ok_or_else(|| "Vulkan AssetPreview не запущен".to_string())?;

    if vk.scene != SceneId::AssetPreview {
        return Err("Renderer работает не в режиме AssetPreview".into());
    }

    renderer::preview_asset(vk, AssetPreviewRequest::Clear)
}

/// Скрыть/показать нативный Vulkan-вьюпорт (пока открыта модалка выбора текстуры)
#[tauri::command]
pub fn vk_set_visible(window: Window, visible: bool) -> Result<(), String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;
    if let Some(vk) = guard.as_ref() {
        if vk.scene != SceneId::Editor {
            return Err("Эта команда доступна только в режиме Editor".into());
        }

        renderer::set_visible(vk, visible);
    }
    Ok(())
}

#[tauri::command]
pub fn resize_vulkan(window: Window, x: i32, y: i32, w: i32, h: i32) -> Result<(), String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;

    if let Some(vk) = guard.as_ref() {
        if vk.scene != SceneId::Editor {
            return Err("Эта команда доступна только в режиме Editor".into());
        }

        if vk.scene == SceneId::Editor {
            renderer::resize(vk, x, y, w.max(1), h.max(1));
        }
    }

    Ok(())
}

#[tauri::command]
pub fn resize_asset_preview(window: Window, x: i32, y: i32, w: i32, h: i32) -> Result<(), String> {
    let state = window.state::<AppState>();
    let guard = state.renderer.lock().map_err(|e| e.to_string())?;

    if let Some(vk) = guard.as_ref() {
        if vk.scene == SceneId::AssetPreview {
            renderer::resize(vk, x, y, w.max(1), h.max(1));
            renderer::set_visible(vk, w >= 2 && h >= 2);
        }
    }

    Ok(())
}

fn stop_vulkan_scene(window: Window, scene_id: SceneId) -> Result<(), String> {
    let state = window.state::<AppState>();

    let handle = {
        let mut guard = state.renderer.lock().map_err(|e| e.to_string())?;

        if guard.as_ref().is_some_and(|vk| vk.scene == scene_id) {
            guard.take()
        } else {
            None
        }
    };

    if let Some(handle) = handle {
        renderer::stop(handle).map_err(|error| format!("{error:#}"))?;
    }

    Ok(())
}

#[tauri::command]
pub fn stop_vulkan(window: Window) -> Result<(), String> {
    stop_vulkan_scene(window, SceneId::Editor)
}

#[tauri::command]
pub fn stop_asset_preview(window: Window) -> Result<(), String> {
    stop_vulkan_scene(window, SceneId::AssetPreview)
}

#[cfg(test)]
mod renderer_path_tests {
    use super::resolve_gta_root;

    #[test]
    fn resolves_existing_directory_to_canonical_path() {
        let path = std::env::current_dir().expect("Текущая рабочая директория должна существовать");
        let expected = path
            .canonicalize()
            .expect("Текущая директория должна канонизироваться")
            .to_string_lossy()
            .into_owned();

        let actual = resolve_gta_root(&path.to_string_lossy())
            .expect("Существующая директория должна приниматься");

        assert_eq!(actual, expected);
    }

    #[test]
    fn rejects_empty_gta_root() {
        let error = resolve_gta_root(" ").expect_err("Пустой путь GTA должен отклоняться");

        assert!(error.contains("Не указан путь"));
    }

    #[test]
    fn rejects_file_as_gta_root() {
        let file = std::env::current_exe().expect("Исполняемый файл тестов должен существовать");

        let error = resolve_gta_root(&file.to_string_lossy())
            .expect_err("Файл не может использоваться как каталог GTA");

        assert!(error.contains("не является директорией"));
    }
}
