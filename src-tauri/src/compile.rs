//! Invoke pawncc to compile .pwn → .amx
use crate::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, SourceLocation,
    SourcePosition, SourceRange,
};

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct CompileResult {
    pub success: bool,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub output_amx: Option<String>,
    pub command: String,

    /// Структурированные сообщения Pawn Compiler.
    ///
    /// Содержит ошибки, предупреждения и информационные сообщения,
    /// извлечённые из stdout и stderr.
    pub diagnostics: Vec<Diagnostic>,
}

// =============================================================
// Pawn Compiler Diagnostics
// =============================================================

/// Семейство машинных кодов диагностики Pawn Compiler.
const PAWNCC_CODE_PREFIX: &str = "PAWNCC";

/// Извлекает часть строки после ASCII-префикса без учёта регистра.
fn strip_ascii_prefix<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let actual_prefix = value.get(..prefix.len())?;

    if !actual_prefix.eq_ignore_ascii_case(prefix) {
        return None;
    }

    let remainder = &value[prefix.len()..];

    if remainder.is_empty()
        || remainder.starts_with(':')
        || remainder.starts_with(' ')
        || remainder.starts_with('\t')
    {
        Some(remainder)
    } else {
        None
    }
}

/// Разбирает позицию, указанную Pawn Compiler.
///
/// Поддерживаемые варианты:
/// - 12
/// - 12, 5
/// - 12 -- 14
///
/// Нумерация Pawn Compiler считается начинающейся с единицы.
/// Преобразование в LSP-координаты выполняется отдельно.
fn parse_compiler_line_position(value: &str) -> Option<(u32, Option<u32>)> {
    let (line_part, column_part) = match value.split_once(',') {
        Some((line, column)) => (line, Some(column)),
        None => (value, None),
    };

    let line_token = line_part.trim().split_whitespace().next()?;

    let line = line_token.parse::<u32>().ok()?;

    if line == 0 {
        return None;
    }

    let column = column_part
        .and_then(|column| column.trim().split_whitespace().next())
        .and_then(|column| column.parse::<u32>().ok());

    Some((line, column))
}

/// Извлекает путь, строку, столбец и текст диагностики.
///
/// Основной формат Pawn Compiler:
///
/// file.pwn(12) : error 017: undefined symbol
///
/// Также поддерживается:
///
/// file.pwn(12, 5) : error 017: undefined symbol
///
/// Поиск выполняется с конца строки, чтобы скобки в сообщении
/// или имени каталога не мешали поиску позиции компилятора.
fn split_compiler_location(line: &str) -> Option<(&str, u32, Option<u32>, &str)> {
    let mut boundary = line.len();

    while let Some(open) = line.get(..boundary)?.rfind('(') {
        let after_open = line.get(open + 1..)?;
        let close_relative = after_open.find(')')?;
        let close = open + 1 + close_relative;

        let suffix = line.get(close + 1..)?.trim_start();

        let Some(payload) = suffix.strip_prefix(':') else {
            boundary = open;
            continue;
        };

        let position_text = line.get(open + 1..close)?;

        let Some((line_number, column)) = parse_compiler_line_position(position_text) else {
            boundary = open;
            continue;
        };

        let path = line.get(..open)?.trim().trim_matches('"').trim();

        if path.is_empty() {
            boundary = open;
            continue;
        }

        return Some((path, line_number, column, payload.trim_start()));
    }

    None
}

/// Кодирует путь для использования внутри URI.
///
/// Не использует внешние зависимости.
///
/// Сохраняет:
/// - латинские буквы;
/// - цифры;
/// - `/`, `:`, `-`, `_`, `.`, `~`.
///
/// Остальные UTF-8 байты кодируются через %XX.
fn encode_file_uri_path(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    let mut encoded = String::with_capacity(path.len());

    for byte in path.bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b':' | b'-' | b'_' | b'.' | b'~');

        if is_unreserved {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }

    encoded
}

/// Преобразует абсолютный путь в file:// URI.
///
/// Поддерживает:
/// - Windows: C:\Projects\main.pwn
/// - POSIX: /home/user/main.pwn
///
/// Относительные пути намеренно не преобразуются:
/// без рабочего каталога компилятора невозможно гарантировать,
/// что такой URI указывает на правильный файл.
pub(crate) fn file_path_to_uri(path: &str) -> Option<String> {
    let normalized = path.trim().trim_matches('"').replace('\\', "/");

    if normalized.is_empty() {
        return None;
    }

    let bytes = normalized.as_bytes();

    let is_windows_absolute =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/';

    let absolute_path = if normalized.starts_with('/') {
        normalized
    } else if is_windows_absolute {
        format!("/{normalized}")
    } else {
        return None;
    };

    let encoded = encode_file_uri_path(&absolute_path);

    Some(format!("file://{encoded}"))
}

/// Разбирает содержимое диагностической части строки.
///
/// Поддерживает:
/// - error 017: ...
/// - warning 203: ...
/// - fatal error 100: ...
/// - error: ...
/// - warning: ...
/// - note: ...
/// - info: ...
/// - hint: ...
fn parse_compiler_payload(
    payload: &str,
) -> Option<(DiagnosticSeverity, &'static str, Option<String>, String)> {
    let payload = payload.trim();

    if payload.is_empty() {
        return None;
    }

    let (severity, family, remainder) =
        if let Some(rest) = strip_ascii_prefix(payload, "fatal error") {
            (DiagnosticSeverity::Error, "FATAL_ERROR", rest)
        } else if let Some(rest) = strip_ascii_prefix(payload, "error") {
            (DiagnosticSeverity::Error, "ERROR", rest)
        } else if let Some(rest) = strip_ascii_prefix(payload, "warning") {
            (DiagnosticSeverity::Warning, "WARNING", rest)
        } else if let Some(rest) = strip_ascii_prefix(payload, "information") {
            (DiagnosticSeverity::Information, "INFORMATION", rest)
        } else if let Some(rest) = strip_ascii_prefix(payload, "info") {
            (DiagnosticSeverity::Information, "INFORMATION", rest)
        } else if let Some(rest) = strip_ascii_prefix(payload, "note") {
            (DiagnosticSeverity::Information, "NOTE", rest)
        } else if let Some(rest) = strip_ascii_prefix(payload, "hint") {
            (DiagnosticSeverity::Hint, "HINT", rest)
        } else {
            return None;
        };

    let remainder = remainder.trim_start();

    let (native_code, message) = match remainder.split_once(':') {
        Some((candidate, message)) => {
            let candidate = candidate.trim();

            if !candidate.is_empty()
                && candidate.len() <= 8
                && candidate.bytes().all(|byte| byte.is_ascii_digit())
            {
                (Some(candidate.to_owned()), message.trim().to_owned())
            } else if candidate.is_empty() {
                (None, message.trim().to_owned())
            } else {
                (None, remainder.trim().to_owned())
            }
        }
        None => (None, remainder.trim().to_owned()),
    };

    if message.is_empty() {
        return None;
    }

    Some((severity, family, native_code, message))
}

/// Разбирает одну строку вывода Pawn Compiler.
fn parse_compiler_diagnostic_line(line: &str) -> Option<Diagnostic> {
    let line = line.trim();

    if line.is_empty() {
        return None;
    }

    let (payload, location_data) = match split_compiler_location(line) {
        Some((path, line_number, column, payload)) => (payload, Some((path, line_number, column))),
        None => (line, None),
    };

    let (severity, family, native_code, message) = parse_compiler_payload(payload)?;

    let code = match native_code {
        Some(native_code) => {
            format!("{PAWNCC_CODE_PREFIX}_{family}_{native_code}")
        }
        None => {
            format!("{PAWNCC_CODE_PREFIX}_{family}")
        }
    };

    let code =
        DiagnosticCode::new(code).expect("generated Pawn Compiler diagnostic code must be valid");

    let mut diagnostic = Diagnostic::new(severity, DiagnosticSource::Compiler, code, message);

    if let Some((path, line_number, column)) = location_data {
        if let Some(uri) = file_path_to_uri(path) {
            // Pawn Compiler использует нумерацию с единицы.
            // LSP использует нумерацию с нуля.
            //
            // Если столбец отсутствует, используем начало строки.
            // Это пустой диапазон, а не утверждение о длине ошибки.
            let position = SourcePosition::new(
                line_number.saturating_sub(1),
                column.unwrap_or(1).saturating_sub(1),
            );

            let location = SourceLocation::new(uri, SourceRange::empty(position));

            if let Ok(location) = location {
                diagnostic = diagnostic.with_location(location);
            }
        }
    }

    Some(diagnostic)
}

/// Разбирает stdout и stderr Pawn Compiler.
///
/// Повторяющиеся полностью идентичные сообщения удаляются.
///
/// Исходный stdout/stderr при этом остаётся в CompileResult
/// без изменений и доступен для подробного журнала.
pub fn parse_compiler_diagnostics(stdout: &str, stderr: &str) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    for line in stdout.lines().chain(stderr.lines()) {
        let Some(diagnostic) = parse_compiler_diagnostic_line(line) else {
            continue;
        };

        if !diagnostics.contains(&diagnostic) {
            diagnostics.push(diagnostic);
        }
    }

    diagnostics
}

fn validate_extra_args(extra_args: &[String]) -> Result<(), String> {
    for arg in extra_args {
        if arg.contains('\0') {
            return Err("Аргумент компилятора содержит недопустимый символ".into());
        }

        // Include и output контролируются backend.
        // @response-file также запрещаем, чтобы нельзя было
        // передать дополнительные параметры через внешний файл.
        if arg.starts_with("-i")
            || arg.starts_with("-I")
            || arg.starts_with("-o")
            || arg.starts_with('@')
        {
            return Err(format!("Аргумент компилятора запрещён: {arg}"));
        }
    }

    Ok(())
}

pub fn compile_pwn(
    pawncc: &Path,
    source: &Path,
    include_dirs: &[PathBuf],
    extra_args: &[String],
) -> Result<CompileResult, String> {
    compile_pwn_with_cancel(pawncc, source, include_dirs, extra_args, || false)
}

/// Запускает pawncc с возможностью остановить дочерний процесс.
///
/// stdout и stderr читаются отдельными потоками, чтобы заполнение pipe
/// не заблокировало компилятор во время ожидания завершения.
pub fn compile_pwn_with_cancel<F>(
    pawncc: &Path,
    source: &Path,
    include_dirs: &[PathBuf],
    extra_args: &[String],
    mut is_cancelled: F,
) -> Result<CompileResult, String>
where
    F: FnMut() -> bool,
{
    use std::io::Read;
    use std::process::Stdio;
    use std::thread;
    use std::time::Duration;

    if !pawncc.is_file() {
        return Err(format!(
            "pawncc не найден: {}\nУкажи путь в настройках проекта (pawncc.exe из папки pawno).",
            pawncc.display()
        ));
    }
    if !source.is_file() {
        return Err(format!("Исходник не найден: {}", source.display()));
    }

    for include_dir in include_dirs {
        if !include_dir.is_dir() {
            return Err(format!(
                "Include directory не найден: {}",
                include_dir.display()
            ));
        }
    }

    validate_extra_args(extra_args)?;

    if source.parent().is_none() {
        return Err("Не удалось определить папку исходника".into());
    }

    let amx = source.with_extension("amx");

    let mut args: Vec<String> = vec![];
    for inc in include_dirs {
        args.push(format!("-i{}", inc.display()));
    }
    args.extend(extra_args.iter().cloned());
    args.push(source.display().to_string());
    args.push(format!("-o{}", amx.display()));

    let cmd_str = format!(
        "{} {}",
        pawncc.display(),
        args.iter()
            .map(|arg| {
                if arg.contains(' ') {
                    format!("\\\"{arg}\\\"")
                } else {
                    arg.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    );

    let mut child = Command::new(pawncc)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Не удалось запустить pawncc: {error}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Не удалось получить stdout процесса pawncc".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "Не удалось получить stderr процесса pawncc".to_string())?;

    let stdout_reader = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut reader = stdout;
        reader.read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let stderr_reader = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut reader = stderr;
        reader.read_to_end(&mut bytes)?;
        Ok(bytes)
    });

    let status = loop {
        if is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            return Err("Компиляция Pawn отменена".to_string());
        }

        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(format!("Не удалось проверить состояние pawncc: {error}"));
            }
        }
    };

    let stdout_bytes = stdout_reader
        .join()
        .map_err(|_| "Поток чтения stdout pawncc завершился аварийно".to_string())?
        .map_err(|error| format!("Не удалось прочитать stdout pawncc: {error}"))?;
    let stderr_bytes = stderr_reader
        .join()
        .map_err(|_| "Поток чтения stderr pawncc завершился аварийно".to_string())?
        .map_err(|error| format!("Не удалось прочитать stderr pawncc: {error}"))?;

    let stdout = String::from_utf8_lossy(&stdout_bytes).to_string();
    let stderr = String::from_utf8_lossy(&stderr_bytes).to_string();
    let diagnostics = parse_compiler_diagnostics(&stdout, &stderr);

    let code = status.code().unwrap_or(-1);
    let success = status.success() && amx.exists();

    Ok(CompileResult {
        success,
        exit_code: code,
        stdout,
        stderr,
        output_amx: if amx.exists() {
            Some(amx.display().to_string())
        } else {
            None
        },
        command: cmd_str,
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::{file_path_to_uri, parse_compiler_diagnostics, validate_extra_args};

    use crate::diagnostics::{DiagnosticSeverity, DiagnosticSource, SourcePosition};

    #[test]
    fn allows_normal_pawn_arguments() {
        let args = vec![
            "-d3".to_string(),
            "-;+".to_string(),
            "-(+".to_string(),
            "-O2".to_string(),
        ];

        assert!(validate_extra_args(&args).is_ok());
    }

    #[test]
    fn rejects_custom_include_arguments() {
        let args = vec!["-iC:\\outside\\includes".to_string()];

        assert!(validate_extra_args(&args).is_err());
    }

    #[test]
    fn rejects_custom_output_arguments() {
        let args = vec!["-oC:\\outside\\malicious.amx".to_string()];

        assert!(validate_extra_args(&args).is_err());
    }

    #[test]
    fn rejects_response_files() {
        let args = vec!["@compiler.rsp".to_string()];

        assert!(validate_extra_args(&args).is_err());
    }

    // ---------------------------------------------------------
    // Pawn Compiler Diagnostics tests
    // ---------------------------------------------------------

    #[test]
    fn parses_pawn_compiler_error() {
        let stdout = concat!(
            "C:\\Projects\\samp\\gamemodes\\main.pwn(12) : ",
            "error 017: undefined symbol \"MissingFunction\""
        );

        let diagnostics = parse_compiler_diagnostics(stdout, "");

        assert_eq!(diagnostics.len(), 1);

        let diagnostic = &diagnostics[0];

        assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);

        assert_eq!(diagnostic.source, DiagnosticSource::Compiler);

        assert_eq!(diagnostic.code.as_str(), "PAWNCC_ERROR_017");

        assert_eq!(diagnostic.message, "undefined symbol \"MissingFunction\"");
    }

    #[test]
    fn parses_pawn_compiler_warning_from_stderr() {
        let stderr = concat!(
            "C:\\Projects\\samp\\gamemodes\\main.pwn(25) : ",
            "warning 203: symbol is never used"
        );

        let diagnostics = parse_compiler_diagnostics("", stderr);

        assert_eq!(diagnostics.len(), 1);

        let diagnostic = &diagnostics[0];

        assert_eq!(diagnostic.severity, DiagnosticSeverity::Warning);

        assert_eq!(diagnostic.code.as_str(), "PAWNCC_WARNING_203");

        assert_eq!(diagnostic.message, "symbol is never used");
    }

    #[test]
    fn parses_fatal_pawn_compiler_error() {
        let stderr = concat!(
            "C:\\Projects\\samp\\gamemodes\\main.pwn(1) : ",
            "fatal error 100: cannot read from file"
        );

        let diagnostics = parse_compiler_diagnostics("", stderr);

        assert_eq!(diagnostics.len(), 1);

        let diagnostic = &diagnostics[0];

        assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);

        assert_eq!(diagnostic.code.as_str(), "PAWNCC_FATAL_ERROR_100");

        assert_eq!(diagnostic.message, "cannot read from file");
    }

    #[test]
    fn extracts_windows_file_uri() {
        let uri = file_path_to_uri(r"C:\Projects\My Project\gamemodes\main.pwn").unwrap();

        assert_eq!(uri, "file:///C:/Projects/My%20Project/gamemodes/main.pwn");
    }

    #[test]
    fn extracts_posix_file_uri() {
        let uri = file_path_to_uri("/home/user/My Project/main.pwn").unwrap();

        assert_eq!(uri, "file:///home/user/My%20Project/main.pwn");
    }

    #[test]
    fn refuses_relative_file_uri() {
        assert!(file_path_to_uri("gamemodes/main.pwn").is_none());
    }

    #[test]
    fn attaches_lsp_location_to_compiler_error() {
        let stdout = concat!(
            "C:\\Projects\\samp\\gamemodes\\main.pwn(12) : ",
            "error 017: undefined symbol"
        );

        let diagnostics = parse_compiler_diagnostics(stdout, "");

        let location = diagnostics[0]
            .location
            .as_ref()
            .expect("absolute compiler path must produce a location");

        assert_eq!(location.uri, "file:///C:/Projects/samp/gamemodes/main.pwn");

        assert_eq!(location.range.start, SourcePosition::new(11, 0));

        assert_eq!(location.range.end, SourcePosition::new(11, 0));
    }

    #[test]
    fn converts_compiler_column_to_zero_based_position() {
        let stdout = concat!(
            "C:\\Projects\\samp\\gamemodes\\main.pwn(12, 5) : ",
            "error 017: undefined symbol"
        );

        let diagnostics = parse_compiler_diagnostics(stdout, "");

        let location = diagnostics[0].location.as_ref().unwrap();

        assert_eq!(location.range.start, SourcePosition::new(11, 4));
    }

    #[test]
    fn supports_error_without_native_code() {
        let diagnostics = parse_compiler_diagnostics("error: compiler failed", "");

        assert_eq!(diagnostics.len(), 1);

        assert_eq!(diagnostics[0].code.as_str(), "PAWNCC_ERROR");

        assert_eq!(diagnostics[0].message, "compiler failed");
    }

    #[test]
    fn parses_information_message() {
        let diagnostics = parse_compiler_diagnostics("note: compilation completed", "");

        assert_eq!(diagnostics.len(), 1);

        assert_eq!(diagnostics[0].severity, DiagnosticSeverity::Information);

        assert_eq!(diagnostics[0].code.as_str(), "PAWNCC_NOTE");
    }

    #[test]
    fn parses_hint_message() {
        let diagnostics = parse_compiler_diagnostics("hint: consider using a constant", "");

        assert_eq!(diagnostics.len(), 1);

        assert_eq!(diagnostics[0].severity, DiagnosticSeverity::Hint);

        assert_eq!(diagnostics[0].code.as_str(), "PAWNCC_HINT");
    }

    #[test]
    fn parses_multiple_diagnostics_in_order() {
        let stdout = concat!(
            "Pawn compiler 3.10.10\n",
            "C:\\Projects\\main.pwn(5) : warning 203: unused symbol\n",
            "C:\\Projects\\main.pwn(8) : error 017: undefined symbol\n",
        );

        let stderr = concat!("C:\\Projects\\main.pwn(12) : warning 204: another warning\n",);

        let diagnostics = parse_compiler_diagnostics(stdout, stderr);

        assert_eq!(diagnostics.len(), 3);

        assert_eq!(diagnostics[0].severity, DiagnosticSeverity::Warning);

        assert_eq!(diagnostics[1].severity, DiagnosticSeverity::Error);

        assert_eq!(diagnostics[2].severity, DiagnosticSeverity::Warning);
    }

    #[test]
    fn ignores_compiler_banner_and_normal_output() {
        let stdout = concat!(
            "Pawn compiler 3.10.10\n",
            "Copyright (c) 1997-2006 ITB CompuPhase\n",
            "Header size:           1234 bytes\n",
            "Code size:              5678 bytes\n",
            "Data size:               128 bytes\n",
            "Total requirements:     7040 bytes\n",
        );

        let diagnostics = parse_compiler_diagnostics(stdout, "");

        assert!(diagnostics.is_empty());
    }

    #[test]
    fn ignores_empty_output() {
        let diagnostics = parse_compiler_diagnostics("", "");

        assert!(diagnostics.is_empty());
    }

    #[test]
    fn removes_identical_duplicate_diagnostics() {
        let line = concat!(
            "C:\\Projects\\main.pwn(5) : ",
            "error 017: undefined symbol"
        );

        let diagnostics = parse_compiler_diagnostics(line, line);

        assert_eq!(diagnostics.len(), 1);
    }

    #[test]
    fn preserves_colons_inside_diagnostic_message() {
        let diagnostics =
            parse_compiler_diagnostics("error 017: invalid value: expected integer", "");

        assert_eq!(diagnostics.len(), 1);

        assert_eq!(diagnostics[0].message, "invalid value: expected integer");
    }

    #[test]
    fn parses_relative_path_diagnostic_without_invalid_uri() {
        let diagnostics =
            parse_compiler_diagnostics("gamemodes/main.pwn(12) : error 017: undefined symbol", "");

        assert_eq!(diagnostics.len(), 1);

        assert_eq!(diagnostics[0].code.as_str(), "PAWNCC_ERROR_017");

        // Не создаём ложный абсолютный URI из относительного пути.
        assert!(diagnostics[0].location.is_none());
    }

    #[test]
    fn supports_case_insensitive_severity_prefix() {
        let diagnostics = parse_compiler_diagnostics("ERROR 017: undefined symbol", "");

        assert_eq!(diagnostics.len(), 1);

        assert_eq!(diagnostics[0].severity, DiagnosticSeverity::Error);
    }
}
