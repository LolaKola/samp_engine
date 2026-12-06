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

pub fn compile_pwn(
    pawncc: &Path,
    source: &Path,
    include_dirs: &[PathBuf],
    extra_args: &[String],
) -> Result<CompileResult, String> {
    if !pawncc.exists() {
        return Err(format!(
            "pawncc не найден: {}\nУкажи путь в настройках проекта (pawncc.exe из папки pawno).",
            pawncc.display()
        ));
    }
    if !source.exists() {
        return Err(format!("Исходник не найден: {}", source.display()));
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
