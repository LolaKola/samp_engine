//! Project create / open / save for Samp Engine.
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const PROJECT_FILE: &str = "samp_engine.project.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub pawncc_path: String,
    pub include_paths: Vec<String>,
    pub compile_args: Vec<String>,
    pub auto_save: bool,
    pub theme: String,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            // relative to project root — resolved at compile time
            pawncc_path: "pawno/pawncc.exe".into(),
            include_paths: vec!["pawno/include".into()],
            compile_args: vec!["-d3".into(), "-;+".into(), "-(+".into()],
            auto_save: true,
            theme: "dark".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub version: u32,
    pub name: String,
    pub created_at: String,

    /// Пользовательский Pawn Source.
    pub main_script: String,

    /// Pawn Source, созданный Visual Compiler.
    ///
    /// Отдельный файл, не предназначенный для перезаписи main_script.
    ///
    /// serde(default) обеспечивает совместимость со старыми manifest.
    #[serde(default)]
    pub generated_script: String,

    /// SourceMap для Pawn Source, созданного Visual Compiler.
    ///
    /// Отдельный JSON-файл рядом с Generated Pawn.
    /// При отсутствии в старом manifest восстанавливается автоматически.
    #[serde(default)]
    pub generated_source_map: String,

    /// JSON VisualProject.
    pub visual_graph: String,

    pub settings: ProjectSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub root: String,
    pub manifest: ProjectManifest,
}

// ============================================================================
// GENERATED PAWN SOURCE PATH
// ============================================================================

/// Создаёт путь Generated Pawn Source на основании основного скрипта.
///
/// Примеры:
///
/// gamemodes/main.pwn
/// -> gamemodes/main.rust-generated.pwn
///
/// scripts/core.pwn
/// -> scripts/core.rust-generated.pwn
///
/// Поддерживает пути с Windows-разделителями.
fn default_generated_script_path(main_script: &str) -> String {
    let normalized = main_script.replace('\\', "/");

    let separator_index = normalized.rfind('/');

    let extension_index = normalized.rfind('.').filter(|index| {
        separator_index.map_or(true, |separator| *index > separator)
    });

    let stem = extension_index.map_or(
        normalized.as_str(),
        |index| &normalized[..index]
    );

    format!("{stem}.rust-generated.pwn")
}

// ============================================================================
// GENERATED SOURCE MAP PATH
// ============================================================================

/// Создаёт путь для SourceMap на основании Generated Pawn.
///
/// gamemodes/main.rust-generated.pwn
/// ->
/// gamemodes/main.rust-generated.source-map.json
fn default_generated_source_map_path(generated_script: &str) -> String {
    let normalized = generated_script.replace('\\', "/");

    let separator_index = normalized.rfind('/');

    let extension_index = normalized.rfind('.').filter(|index| {
        separator_index.map_or(true, |separator| *index > separator)
    });

    let stem = extension_index.map_or(
        normalized.as_str(),
        |index| &normalized[..index],
    );

    format!("{stem}.source-map.json")
}

/// Проверяет и восстанавливает путь Generated SourceMap.
///
/// SourceMap не может перезаписывать:
/// - main_script;
/// - generated_script;
/// - visual_graph;
/// - root manifest;
/// - internal manifest.
fn normalize_manifest_generated_source_map(
    manifest: &mut ProjectManifest,
) -> Result<(), String> {
    if manifest.generated_source_map.trim().is_empty() {
        manifest.generated_source_map =
            default_generated_source_map_path(&manifest.generated_script);
    }

    let map_identity = project_path_identity(
        &manifest.generated_source_map,
    );

    let protected_paths = [
        manifest.main_script.as_str(),
        manifest.generated_script.as_str(),
        manifest.visual_graph.as_str(),
        PROJECT_FILE,
        ".samp_engine/project.json",
    ];

    for protected_path in protected_paths {
        if map_identity == project_path_identity(protected_path) {
            return Err(format!(
                "Generated SourceMap не может перезаписывать защищённый файл: {}",
                protected_path
            ));
        }
    }

    let normalized = manifest.generated_source_map.replace('\\', "/");
    let path = Path::new(&normalized);

    if normalized.trim().is_empty()
        || normalized.contains(':')
        || path.is_absolute()
        || path.components().any(|component| {
            !matches!(
                component,
                std::path::Component::Normal(_)
            )
        })
    {
        return Err(format!(
            "Недопустимый Generated SourceMap path: {}",
            manifest.generated_source_map
        ));
    }

    Ok(())
}

/// Нормализует путь для сравнения.
///
/// Сравнение без учёта регистра намеренно строже на Unix,
/// чтобы проект не создавал конфликтующие пути при переносе на Windows.
fn project_path_identity(path: &str) -> String {
    path.replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/")
        .to_ascii_lowercase()
}

/// Проверяет и при необходимости восстанавливает Generated Source Path.
///
/// Защищает пользовательские файлы:
/// - main_script;
/// - visual_graph;
/// - root manifest;
/// - internal manifest.
///
/// Абсолютные пути, traversal и Windows drive-prefix отклоняются.
fn normalize_manifest_generated_script(
    manifest: &mut ProjectManifest,
) -> Result<(), String> {
    let generated_identity = project_path_identity(
        &manifest.generated_script
    );

    let main_identity = project_path_identity(
        &manifest.main_script
    );

    // Миграция старого manifest или исправление совпадающего пути.
    if generated_identity.is_empty()
        || generated_identity == main_identity
    {
        manifest.generated_script =
            default_generated_script_path(&manifest.main_script);
    }

    let generated_identity = project_path_identity(
        &manifest.generated_script
    );

    let protected_paths = [
        manifest.main_script.as_str(),
        manifest.visual_graph.as_str(),
        PROJECT_FILE,
        ".samp_engine/project.json",
    ];

    for protected_path in protected_paths {
        if generated_identity == project_path_identity(protected_path) {
            return Err(format!(
                "Generated Pawn Source не может перезаписывать защищённый файл: {}",
                protected_path
            ));
        }
    }

    let normalized = manifest.generated_script.replace('\\', "/");
    let path = Path::new(&normalized);

    if normalized.trim().is_empty()
        || normalized.contains(':')
        || path.is_absolute()
        || path.components().any(|component| {
            !matches!(
                component,
                std::path::Component::Normal(_)
            )
        })
    {
        return Err(format!(
            "Недопустимый Generated Pawn Source path: {}",
            manifest.generated_script
        ));
    }

    normalize_manifest_generated_source_map(manifest)
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

const DEFAULT_PWN: &str = r#"// Generated by Samp Engine
#include <a_samp>

public OnGameModeInit()
{
    SetGameModeText("Samp Engine");
    print("Samp Engine gamemode loaded");
    return 1;
}

public OnPlayerConnect(playerid)
{
    return 1;
}

main() {}
"#;

const DEFAULT_CFG: &str = r#"echo Executing Server Config...
lanmode 0
rcon_password changeme
maxplayers 50
port 7777
hostname Samp Engine Server
gamemode0 main 1
announce 0
query 1
weburl www.sa-mp.com
maxnpc 0
onfoot_rate 40
incar_rate 40
weapon_rate 40
stream_distance 300.0
stream_rate 1000
language Russian
"#;

/// Рекурсивное копирование папки ресурсов сервера в проект (pawno, plugins, exe и т.д.)
fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_all(&from, &to)?; // вложенные папки (pawno/include и т.п.)
        } else {
            fs::copy(&from, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn validate_project_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Имя проекта не может быть пустым".into());
    }

    if name.trim() != name {
        return Err("Имя проекта не должно начинаться или заканчиваться пробелом".into());
    }

    if name == "." || name == ".." {
        return Err("Недопустимое имя проекта".into());
    }

    // Запрещаем разделители путей и недопустимые символы Windows.
    if name.chars().any(|ch| {
        ch.is_control() || matches!(ch, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
    }) {
        return Err("Имя проекта содержит недопустимые символы".into());
    }

    if name.ends_with('.') {
        return Err("Имя проекта не может заканчиваться точкой".into());
    }

    // Windows запрещает такие имена даже с расширениями: CON.txt, NUL.log и т.д.
    let device_name = name.split('.').next().unwrap_or(name).to_ascii_uppercase();

    if matches!(
        device_name.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err("Это имя зарезервировано системой Windows".into());
    }

    Ok(())
}

pub fn create_project(
    parent_dir: &Path,
    name: &str,
    bundled_resources: Option<&Path>,
) -> Result<ProjectInfo, String> {
    validate_project_name(name)?;

    let root = parent_dir.join(name);
    if root.exists() {
        return Err(format!("Папка уже существует: {}", root.display()));
    }
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;

    // Copy full SA-MP server resources (pawno, plugins, samp-server.exe, include, …)
    if let Some(res) = bundled_resources {
        if res.is_dir() {
            copy_dir_all(res, &root)?;
        }
    }

    // Ensure required folders
    for d in [
        "gamemodes",
        "filterscripts",
        "includes",
        "scriptfiles",
        "logs",
        "plugins",
        "pawno/include",
        ".samp_engine",
    ] {
        fs::create_dir_all(root.join(d)).ok();
    }

    let mut settings = ProjectSettings::default();
    let local_cc = root.join("pawno/pawncc.exe");
    if local_cc.exists() {
        settings.pawncc_path = "pawno/pawncc.exe".into();
    }
    // Prefer project-local includes
    settings.include_paths = vec!["pawno/include".into(), "include".into(), "includes".into()];

    let main_script = "gamemodes/main.pwn".to_string();

    let generated_script =
        default_generated_script_path(&main_script);

    let mut manifest = ProjectManifest {
        version: 1,
        name: name.into(),
        created_at: now_iso(),

        main_script: main_script.clone(),

        generated_script: generated_script.clone(),

        generated_source_map:
            default_generated_source_map_path(&generated_script),

        visual_graph: "gamemodes/main.graph.json".into(),

        settings,
    };

    normalize_manifest_generated_script(&mut manifest)?;

    // Manifest lives in .samp_engine/
    write_json(&root.join(".samp_engine/project.json"), &manifest)?;

    // Compatibility copy at project root.
    write_json(&root.join(PROJECT_FILE), &manifest)?;

    // Default pwn from template if missing
    let pwn_path = root.join("gamemodes/main.pwn");
    if !pwn_path.exists() {
        let template = root.join("pawno/new.pwn");
        if template.exists() {
            fs::copy(&template, &pwn_path).map_err(|e| e.to_string())?;
        } else {
            fs::write(&pwn_path, DEFAULT_PWN).map_err(|e| e.to_string())?;
        }
    }

    // Default visual graph with all callback nodes
    let graph_path = root.join("gamemodes/main.graph.json");
    if !graph_path.exists() {
        let bundled = bundled_resources
            .map(|r| r.join("default_graph.json"))
            .filter(|p| p.exists());
        if let Some(src) = bundled {
            fs::copy(src, &graph_path).map_err(|e| e.to_string())?;
        } else {
            // inline fallback — minimal but non-empty
            fs::write(&graph_path, include_str!("default_graph.json"))
                .map_err(|e| e.to_string())?;
        }
    }

    if !root.join("server.cfg").exists() {
        fs::write(root.join("server.cfg"), DEFAULT_CFG).map_err(|e| e.to_string())?;
    }

    fs::write(
        root.join("logs/engine.log"),
        format!("[{}] Project created\n", now_iso()),
    )
    .ok();
    fs::write(root.join("logs/server.log"), "").ok();
    fs::write(root.join("logs/compile.log"), "").ok();
    fs::write(
        root.join(".samp_engine/README.txt"),
        "Samp Engine project metadata.\nproject.json — settings\n",
    )
    .ok();

    Ok(ProjectInfo {
        root: root.display().to_string(),
        manifest,
    })
}

fn canonical_project_root(root: &Path) -> Result<PathBuf, String> {
    let canonical = root
        .canonicalize()
        .map_err(|e| format!("Не удалось определить корень проекта: {e}"))?;

    if !canonical.is_dir() {
        return Err("Корень проекта не является папкой".into());
    }

    Ok(canonical)
}

fn existing_project_file(root: &Path, relative_path: &str) -> Result<Option<PathBuf>, String> {
    let candidate = root.join(relative_path);

    match fs::symlink_metadata(&candidate) {
        Ok(_) => resolve_project_file_path(root, relative_path, false).map(Some),

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),

        Err(error) => Err(format!("Не удалось проверить файл проекта: {error}")),
    }
}

pub fn open_project(root: &Path) -> Result<ProjectInfo, String> {
    let canonical_root = canonical_project_root(root)?;

    let file = match existing_project_file(&canonical_root, ".samp_engine/project.json")? {
        Some(path) => path,
        None => existing_project_file(&canonical_root, PROJECT_FILE)?.ok_or_else(|| {
            format!(
                "Не найден project.json / {PROJECT_FILE} в {}",
                canonical_root.display()
            )
        })?,
    };

    let data =
        fs::read_to_string(&file).map_err(|e| format!("Не удалось прочитать manifest: {e}"))?;

    let mut manifest: ProjectManifest = serde_json::from_str(&data).map_err(|e| e.to_string())?;

    if existing_project_file(&canonical_root, "pawno/pawncc.exe")?.is_some() {
        manifest.settings.pawncc_path = "pawno/pawncc.exe".into();
    }

    if manifest.settings.include_paths.is_empty() {
        manifest.settings.include_paths =
            vec!["pawno/include".into(), "include".into(), "includes".into()];
    }

    // ------------------------------------------------------------------------
    // GENERATED SOURCE MANIFEST MIGRATION
    // ------------------------------------------------------------------------
    //
    // Старые проекты не содержат generated_script.
    // Восстанавливаем его без перезаписи main_script.
    //

    normalize_manifest_generated_script(&mut manifest)?;

    Ok(ProjectInfo {
        root: canonical_root.display().to_string(),
        manifest,
    })
}

pub fn save_manifest(
    root: &Path,
    manifest: &ProjectManifest,
) -> Result<(), String> {
    let canonical_root = canonical_project_root(root)?;

    let mut manifest = manifest.clone();

    normalize_manifest_generated_script(&mut manifest)?;

    let metadata_dir = resolve_project_directory_path(
        &canonical_root,
        ".samp_engine",
        true,
    )?;
    
    match fs::symlink_metadata(&metadata_dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err("Символическая ссылка .samp_engine запрещена".into());
            }

            if !metadata.is_dir() {
                return Err(".samp_engine должна быть папкой".into());
            }
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&metadata_dir).map_err(|e| e.to_string())?;
        }

        Err(error) => return Err(error.to_string()),
    }

    let internal_manifest =
        resolve_project_file_path(&canonical_root, ".samp_engine/project.json", true)?;

    let compatibility_manifest = resolve_project_file_path(&canonical_root, PROJECT_FILE, true)?;

    write_json(&internal_manifest, &manifest)?;
    write_json(&compatibility_manifest, &manifest)
}

fn validate_log_file_name(file: &str) -> Result<(), String> {
    let Some(stem) = file.strip_suffix(".log") else {
        return Err("Имя файла журнала должно заканчиваться на .log".into());
    };

    if stem.is_empty()
        || stem.len() > 48
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("Недопустимое имя файла журнала".into());
    }

    Ok(())
}

pub fn append_log(root: &Path, file: &str, line: &str) -> Result<(), String> {
    validate_log_file_name(file)?;

    let canonical_root = root
        .canonicalize()
        .map_err(|e| format!("Не удалось определить корень проекта: {e}"))?;

    if !canonical_root.is_dir() {
        return Err("Корень проекта не является папкой".into());
    }

    let logs_dir = canonical_root.join("logs");

    match fs::symlink_metadata(&logs_dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err("Папка logs должна быть обычной папкой проекта".into());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&logs_dir).map_err(|e| e.to_string())?;
        }
        Err(error) => return Err(error.to_string()),
    }

    // Повторно проверяем каталог после возможного создания.
    let logs_metadata = fs::symlink_metadata(&logs_dir).map_err(|e| e.to_string())?;

    if logs_metadata.file_type().is_symlink() || !logs_metadata.is_dir() {
        return Err("Недопустимый путь к папке logs".into());
    }

    let path = logs_dir.join(file);

    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err("Файл журнала должен быть обычным файлом".into());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }

    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| e.to_string())?;

    writeln!(f, "[{}] {}", now_iso(), line).map_err(|e| e.to_string())?;

    Ok(())
}

/// Разрешает файл внутри корня проекта.
pub fn resolve_project_file_path(
    root: &Path,
    relative_path: &str,
    allow_missing_leaf: bool,
) -> Result<PathBuf, String> {
    crate::filesystem::resolve_file_path(root, relative_path, allow_missing_leaf)
}

/// Разрешает папку внутри корня проекта.
pub fn resolve_project_directory_path(
    root: &Path,
    relative_path: &str,
    allow_missing_leaf: bool,
) -> Result<PathBuf, String> {
    crate::filesystem::resolve_directory_path(root, relative_path, allow_missing_leaf)
}

/// Чтение файла относительно корня проекта.
pub fn read_project_text(root: &Path, relative_path: &str) -> Result<String, String> {
    let path = resolve_project_file_path(root, relative_path, false)?;

    fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Запись файла относительно корня проекта.
pub fn write_project_text(root: &Path, relative_path: &str, content: &str) -> Result<(), String> {
    let path = resolve_project_file_path(root, relative_path, true)?;

    fs::write(&path, content).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn list_project_tree(root: &Path, max_depth: u32) -> Result<Vec<TreeNode>, String> {
    fn walk(dir: &Path, canonical_root: &Path, depth: u32, max_depth: u32) -> Vec<TreeNode> {
        if depth > max_depth {
            return vec![];
        }

        let mut nodes = Vec::new();

        let Ok(rd) = fs::read_dir(dir) else {
            return nodes;
        };

        let mut entries: Vec<_> = rd.flatten().collect();

        entries.sort_by_key(|entry| {
            let is_dir = entry
                .file_type()
                .map(|file_type| file_type.is_dir())
                .unwrap_or(false);

            (!is_dir, entry.file_name())
        });

        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();

            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            // Не обходим символические ссылки.
            if file_type.is_symlink() {
                continue;
            }

            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };

            if metadata.file_type().is_symlink() {
                continue;
            }

            let Ok(canonical_path) = path.canonicalize() else {
                continue;
            };

            if !canonical_path.starts_with(canonical_root) {
                continue;
            }

            if metadata.is_dir() {
                nodes.push(TreeNode {
                    name,
                    path: canonical_path.display().to_string(),
                    is_dir: true,
                    children: walk(&canonical_path, canonical_root, depth + 1, max_depth),
                });
            } else if metadata.is_file() {
                nodes.push(TreeNode {
                    name,
                    path: canonical_path.display().to_string(),
                    is_dir: false,
                    children: vec![],
                });
            }
        }

        nodes
    }

    let canonical_root = root
        .canonicalize()
        .map_err(|e| format!("Не удалось определить корень проекта: {e}"))?;

    if !canonical_root.is_dir() {
        return Err("Корень проекта не является папкой".into());
    }

    // Ограничиваем глубину обхода, чтобы дерево не могло вызвать чрезмерную нагрузку.
    let max_depth = max_depth.min(32);

    Ok(walk(&canonical_root, &canonical_root, 0, max_depth))
}

#[derive(Debug, Clone, Serialize)]
pub struct TreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub children: Vec<TreeNode>,
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let s = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    fs::write(path, s).map_err(|e| e.to_string())
}

/// Resolve pawncc path: absolute, or relative to project root
pub fn resolve_pawncc(root: &Path, stored: &str) -> PathBuf {
    let p = PathBuf::from(stored);
    if p.is_absolute() && p.exists() {
        return p;
    }
    let rel = root.join(stored);
    if rel.exists() {
        return rel;
    }
    // common fallbacks inside project
    for cand in ["pawno/pawncc.exe", "pawno/pawncc", "tools/pawncc.exe"] {
        let c = root.join(cand);
        if c.exists() {
            return c;
        }
    }
    p
}

pub fn find_pawncc_near(root: Option<&Path>) -> Vec<String> {
    let mut out = vec![];
    if let Some(r) = root {
        for cand in ["pawno/pawncc.exe", "pawno/pawncc"] {
            let c = r.join(cand);
            if c.exists() {
                out.push(c.display().to_string());
            }
        }
    }
    for g in [
        r"C:\Pawn\pawno\pawncc.exe",
        r"C:\samp\pawno\pawncc.exe",
        "/usr/local/bin/pawncc",
        "/usr/bin/pawncc",
    ] {
        if Path::new(g).exists() {
            out.push(g.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::validate_project_name;

    #[test]
    fn accepts_valid_project_names() {
        let valid_names = ["My Samp Project", "samp_engine", "project-01", "проект"];

        for name in valid_names {
            assert!(
                validate_project_name(name).is_ok(),
                "Имя должно быть допустимым: {name}"
            );
        }
    }

    #[test]
    fn rejects_invalid_project_names() {
        let invalid_names = [
            "",
            " ",
            ".",
            "..",
            "../outside",
            r"..\outside",
            r"C:\outside",
            "/tmp/outside",
            "bad:name",
            "CON",
            "nul.txt",
            "folder.",
        ];

        for name in invalid_names {
            assert!(
                validate_project_name(name).is_err(),
                "Имя должно быть отклонено: {name}"
            );
        }
    }
}

#[cfg(test)]
mod project_path_tests {
    use super::resolve_project_file_path;

    #[test]
    fn rejects_parent_directory_traversal() {
        let root = std::env::current_dir().unwrap();

        assert!(resolve_project_file_path(&root, "../outside.txt", true).is_err());

        assert!(resolve_project_file_path(&root, "folder/../../outside.txt", true).is_err());
    }

    #[test]
    fn rejects_absolute_paths() {
        let root = std::env::current_dir().unwrap();

        let absolute = root.join("outside.txt").to_string_lossy().into_owned();

        assert!(resolve_project_file_path(&root, &absolute, true).is_err());
    }
}

#[cfg(test)]
mod log_path_tests {
    use super::validate_log_file_name;

    #[test]
    fn accepts_safe_log_names() {
        for name in [
            "engine.log",
            "compile.log",
            "server.log",
            "custom-log_01.log",
        ] {
            assert!(
                validate_log_file_name(name).is_ok(),
                "Имя должно быть допустимым: {name}"
            );
        }
    }

    #[test]
    fn rejects_unsafe_log_names() {
        let invalid_names = [
            "",
            "../outside.log",
            r"..\outside.log",
            "folder/file.log",
            "folder\\file.log",
            "file.txt",
            ".log",
            "bad:name.log",
            "name.log:stream",
        ];

        for name in invalid_names {
            assert!(
                validate_log_file_name(name).is_err(),
                "Имя должно быть отклонено: {name}"
            );
        }
    }
}

#[cfg(test)]
mod manifest_path_tests {
    use super::{open_project, save_manifest, ProjectManifest, ProjectSettings, PROJECT_FILE};
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_project_root() -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();

        let root = std::env::temp_dir().join(format!(
            "samp_engine_manifest_{}_{}",
            std::process::id(),
            timestamp
        ));

        fs::create_dir_all(&root).unwrap();
        root
    }

    fn sample_manifest() -> ProjectManifest {
        ProjectManifest {
            version: 1,
            name: "Manifest Test".into(),
            created_at: "test".into(),
            main_script: "gamemodes/main.pwn".into(),
            visual_graph: "gamemodes/main.graph.json".into(),
            settings: ProjectSettings::default(),
            generated_script: "gamemodes/main.rust-generated.pwn".into(),
            generated_source_map: "gamemodes/main.rust-generated.source-map.json".into(),
        }
    }

    #[test]
    fn rejects_generated_source_map_path_collisions() {
        let root = temp_project_root();

        for invalid_path in [
            "gamemodes/main.pwn",
            "gamemodes/main.graph.json",
            "gamemodes/main.rust-generated.pwn",
            "samp_engine.project.json",
            ".samp_engine/project.json",
        ] {
            let mut manifest = sample_manifest();

            manifest.generated_source_map = invalid_path.into();

            assert!(
                save_manifest(&root, &manifest).is_err(),
                "SourceMap не должен перезаписывать {invalid_path}"
            );
        }

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_generated_source_map_parent_traversal() {
        let root = temp_project_root();

        let mut manifest = sample_manifest();

        manifest.generated_source_map =
            "../outside.source-map.json".into();

        assert!(
            save_manifest(&root, &manifest).is_err(),
            "SourceMap path не должен выходить за корень проекта"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migrates_legacy_manifest_without_generated_script() {
        let root = temp_project_root();

        fs::create_dir_all(root.join(".samp_engine")).unwrap();
        fs::create_dir_all(root.join("gamemodes")).unwrap();

        let mut value = serde_json::to_value(sample_manifest()).unwrap();

        value
            .as_object_mut()
            .unwrap()
            .remove("generated_script");

        value
            .as_object_mut()
            .unwrap()
            .remove("generated_source_map");

        fs::write(
            root.join(".samp_engine/project.json"),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();

        let opened = open_project(&root)
            .expect("Старый manifest должен открываться");

        assert_eq!(
            opened.manifest.generated_script,
            "gamemodes/main.rust-generated.pwn"
        );

        assert_ne!(
            opened.manifest.generated_script,
            opened.manifest.main_script
        );

        assert_eq!(
            opened.manifest.generated_source_map,
            "gamemodes/main.rust-generated.source-map.json"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_generated_script_colliding_with_visual_graph_or_manifest() {
        let root = temp_project_root();

        for invalid_path in [
            "gamemodes/main.graph.json",
            "samp_engine.project.json",
            ".samp_engine/project.json",
        ] {
            let mut manifest = sample_manifest();

            manifest.generated_script = invalid_path.to_string();

            assert!(
                save_manifest(&root, &manifest).is_err(),
                "Generated Source не должен перезаписывать {invalid_path}"
            );
        }

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_generated_script_parent_traversal() {
        let root = temp_project_root();

        let mut manifest = sample_manifest();

        manifest.generated_script = "../outside.pwn".into();

        assert!(
            save_manifest(&root, &manifest).is_err(),
            "Generated Source path не должен выходить за корень проекта"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn saves_and_opens_manifest_with_valid_paths() {
        let root = temp_project_root();
        let manifest = sample_manifest();

        save_manifest(&root, &manifest).unwrap();

        assert!(root.join(".samp_engine/project.json").is_file());
        assert!(root.join(PROJECT_FILE).is_file());

        let opened = open_project(&root).unwrap();

        assert_eq!(opened.manifest.name, manifest.name);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_metadata_path_that_is_a_file() {
        let root = temp_project_root();

        fs::write(root.join(".samp_engine"), "not a directory").unwrap();

        assert!(save_manifest(&root, &sample_manifest()).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_manifest_destination_that_is_a_directory() {
        let root = temp_project_root();

        fs::create_dir_all(root.join(".samp_engine/project.json")).unwrap();

        assert!(save_manifest(&root, &sample_manifest()).is_err());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_project_without_manifest() {
        let root = temp_project_root();

        assert!(open_project(&root).is_err());

        fs::remove_dir_all(root).unwrap();
    }
}
