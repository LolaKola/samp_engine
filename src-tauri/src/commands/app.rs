/// Простая проверочная команда Tauri.
#[tauri::command]
pub fn greet(name: &str) -> String {
    format!("Hello, {}!", name)
}

/// Открывает файл или директорию средствами операционной системы.
#[tauri::command]
pub fn open_path_native(path: String) -> Result<(), String> {
    open::that(&path).map_err(|e| e.to_string())
}
