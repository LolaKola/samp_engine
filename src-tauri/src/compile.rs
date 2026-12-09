//! Invoke pawncc to compile .pwn → .amx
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
            .map(|a| {
                if a.contains(' ') {
                    format!("\"{a}\"")
                } else {
                    a.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    );

    let output = Command::new(pawncc)
        .args(&args)
        .output()
        .map_err(|e| format!("Не удалось запустить pawncc: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let code = output.status.code().unwrap_or(-1);
    let success = output.status.success() && amx.exists();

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
    })
}

#[cfg(test)]
mod tests {
    use super::validate_extra_args;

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
}
