use std::path::PathBuf;

use tauri::{AppHandle, State};

use crate::compile::{compile_pwn, CompileResult};
use crate::project::{
    append_log, find_pawncc_near, resolve_pawncc, resolve_project_directory_path,
    resolve_project_file_path,
};
use crate::{resource_include_dir, AppState};

/// Компилирует Pawn-исходник через pawncc.
#[tauri::command]
pub fn compile_script(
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

/// Ищет доступные сборки pawncc рядом с активным проектом.
#[tauri::command]
pub fn detect_pawncc(
    root: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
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
