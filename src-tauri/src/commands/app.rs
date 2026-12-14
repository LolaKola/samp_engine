use std::time::Duration;

use tauri::{AppHandle, State, WebviewWindow};

use crate::server_proc::stop_server;
use crate::{stop_vulkan_renderer, AppState};

/// Простая проверочная команда Tauri.
#[tauri::command]
pub fn greet(name: &str) -> String {
    format!("Hello, {}!", name)
}

/// Открывает файл или директорию средствами операционной системы.
#[tauri::command]
pub fn open_path_native(path: String) -> Result<(), String> {
    open::that(&path).map_err(|error| error.to_string())
}

// ============================================================================
// APPLICATION SHUTDOWN
// ============================================================================

/// Возвращает состояние запроса на закрытие.
///
/// Используется Frontend после регистрации event listener.
/// Это позволяет восстановить запрос, если событие пришло
/// до окончания регистрации слушателя.
#[tauri::command]
pub fn is_application_close_requested(state: State<'_, AppState>) -> bool {
    state.inner().shutdown_request_pending()
}

/// Подтверждает завершение приложения.
///
/// Команда вызывается только после того, как Frontend:
/// - дождался восстановления проекта;
/// - сохранил Visual Graph;
/// - сохранил все изменённые Pawn-документы.
///
/// Затем останавливаются SA-MP Server и Vulkan Renderer.
/// Только после успешного shutdown разрешается закрыть окно.
#[tauri::command]
pub fn confirm_application_close(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let app_state = state.inner();

    if !app_state.shutdown_request_pending() {
        return Err("Запрос на завершение приложения уже отменён или отсутствует".into());
    }

    // Сначала отменяем задания и дожидаемся освобождения их ресурсов.
    // При timeout закрытие отклоняется, чтобы не уничтожить используемый ресурс.
    app_state
        .jobs
        .cancel_all_and_wait(&app, Duration::from_secs(10))?;

    // После завершения worker-ов корректно останавливаем дочерний SA-MP Server.
    stop_server().map_err(|error| format!("Не удалось остановить SA-MP Server: {error}"))?;

    // Освобождаем Vulkan Renderer после остановки сервера.
    stop_vulkan_renderer(app_state)
        .map_err(|error| format!("Не удалось остановить Vulkan Renderer: {error}"))?;

    // Разрешаем следующий CloseRequested.
    app_state.authorize_shutdown()?;

    // Повторный CloseRequested будет пропущен Rust lifecycle guard.
    if let Err(error) = window.close() {
        app_state.cancel_shutdown_request();

        return Err(format!("Не удалось закрыть окно приложения: {error}"));
    }

    Ok(())
}

/// Отменяет завершение, если сохранение или shutdown завершились ошибкой.
#[tauri::command]
pub fn cancel_application_close(state: State<'_, AppState>) -> Result<(), String> {
    state.inner().cancel_shutdown_request();

    Ok(())
}
