use std::path::Path;

use crate::gta_world::{self, GtaWorldSnapshot};

/// Загружает конфигурацию и размещения карты GTA San Andreas.
///
/// Тяжёлая работа выполняется в blocking thread pool,
/// чтобы не блокировать асинхронный runtime Tauri.
#[tauri::command]
pub async fn load_gta_world(gta_root: String) -> Result<GtaWorldSnapshot, String> {
    if gta_root.trim().is_empty() {
        return Err("Не указан путь к GTA San Andreas".into());
    }

    let root = std::path::PathBuf::from(gta_root);

    tauri::async_runtime::spawn_blocking(move || {
        gta_world::load_world(Path::new(&root))
    })
    .await
    .map_err(|error| format!("Задача загрузки GTA World завершилась ошибкой: {error}"))?
}
