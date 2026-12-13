//! Project create / open / save for Samp Engine.
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::visual::compiler::backend::PawnGeneratedSource;

pub const PROJECT_FILE: &str = "samp_engine.project.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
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

    /// Зафиксированное состояние Generated Artifact Bundle.
    ///
    /// None означает, что проект ещё не имеет подтверждённого
    /// набора Graph + Pawn Source + SourceMap.
    #[serde(default)]
    pub generated_artifacts: Option<GeneratedArtifactsState>,

    /// JSON VisualProject.
    pub visual_graph: String,

    #[serde(default)]
    pub settings: ProjectSettings,
}

// ============================================================================
// GENERATED ARTIFACT LIFECYCLE
// ============================================================================

/// Контрольные отпечатки согласованного набора Generated Artifacts.
///
/// Fingerprints нужны для обнаружения случайного изменения,
/// повреждения или рассинхронизации файлов.
///
/// Это не криптографическая подпись и не механизм защиты от
/// намеренной подмены файлов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedArtifactsState {
    pub revision: u64,

    pub graph_fingerprint: String,
    pub source_fingerprint: String,
    pub source_map_fingerprint: String,

    pub committed_at: String,
}

/// Результат проверки Generated Artifact Bundle.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedArtifactsValidation {
    /// current | stale | missing | untracked
    pub status: String,

    pub revision: Option<u64>,

    pub mismatches: Vec<String>,

    pub state: Option<GeneratedArtifactsState>,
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

    let extension_index = normalized
        .rfind('.')
        .filter(|index| separator_index.map_or(true, |separator| *index > separator));

    let stem = extension_index.map_or(normalized.as_str(), |index| &normalized[..index]);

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

    let extension_index = normalized
        .rfind('.')
        .filter(|index| separator_index.map_or(true, |separator| *index > separator));

    let stem = extension_index.map_or(normalized.as_str(), |index| &normalized[..index]);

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
fn normalize_manifest_generated_source_map(manifest: &mut ProjectManifest) -> Result<(), String> {
    if manifest.generated_source_map.trim().is_empty() {
        manifest.generated_source_map =
            default_generated_source_map_path(&manifest.generated_script);
    }

    let map_identity = project_path_identity(&manifest.generated_source_map);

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
        || path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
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
fn normalize_manifest_generated_script(manifest: &mut ProjectManifest) -> Result<(), String> {
    let generated_identity = project_path_identity(&manifest.generated_script);

    let main_identity = project_path_identity(&manifest.main_script);

    // Миграция старого manifest или исправление совпадающего пути.
    if generated_identity.is_empty() || generated_identity == main_identity {
        manifest.generated_script = default_generated_script_path(&manifest.main_script);
    }

    let generated_identity = project_path_identity(&manifest.generated_script);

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
        || path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(format!(
            "Недопустимый Generated Pawn Source path: {}",
            manifest.generated_script
        ));
    }

    normalize_manifest_generated_source_map(manifest)
}

// ============================================================================
// GENERATED ARTIFACT FINGERPRINT
// ============================================================================

/// Детерминированный FNV-1a 64-bit fingerprint.
///
/// Используется для обнаружения случайных изменений содержимого.
/// Не предназначен для криптографической защиты.
fn artifact_fingerprint(kind: &str, content: &[u8]) -> String {
    const OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = OFFSET_BASIS;

    for byte in kind
        .bytes()
        .chain(std::iter::once(0xff))
        .chain(content.iter().copied())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }

    format!("fnv1a64:{hash:016x}")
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

    let canonical_parent = canonical_project_root(parent_dir)?;

    let root = canonical_parent.join(name);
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
    for directory in [
        "gamemodes",
        "filterscripts",
        "includes",
        "scriptfiles",
        "logs",
        "plugins",
        "pawno/include",
        ".samp_engine",
    ] {
        fs::create_dir_all(root.join(directory)).map_err(|error| {
            format!(
                "Не удалось создать каталог проекта '{}': {error}",
                directory
            )
        })?;
    }

    let mut settings = ProjectSettings::default();
    let local_cc = root.join("pawno/pawncc.exe");
    if local_cc.exists() {
        settings.pawncc_path = "pawno/pawncc.exe".into();
    }
    // Prefer project-local includes
    settings.include_paths = vec!["pawno/include".into(), "include".into(), "includes".into()];

    let main_script = "gamemodes/main.pwn".to_string();

    let generated_script = default_generated_script_path(&main_script);

    let mut manifest = ProjectManifest {
        version: 1,
        name: name.into(),
        created_at: now_iso(),

        main_script: main_script.clone(),

        generated_script: generated_script.clone(),

        generated_source_map: default_generated_source_map_path(&generated_script),

        generated_artifacts: None,

        visual_graph: "gamemodes/main.graph.json".into(),

        settings,
    };

    normalize_manifest_generated_script(&mut manifest)?;

    // Обе копии Manifest записываются согласованно.
    // Если приложение завершится во время записи,
    // Transaction Recovery восстановит предыдущую версию.
    save_manifest(&root, &manifest)?;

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
    .map_err(|error| format!("Не удалось создать .samp_engine/README.txt: {error}"))?;

    let canonical_root = canonical_project_root(&root)?;

    Ok(ProjectInfo {
        root: canonical_root.display().to_string(),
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

// ============================================================================
// LEGACY PROJECT METADATA RECOVERY
// ============================================================================

/// Восстанавливает метаданные старого проекта Samp Engine.
///
/// Миграция разрешена только при наличии двух признаков:
/// - .samp_engine/README.txt — служебный маркер Samp Engine;
/// - gamemodes/main.pwn — существующий пользовательский Pawn Source.
///
/// Существующие Pawn-файлы не изменяются.
/// Существующий Visual Graph также не перезаписывается.
///
/// Если обе копии Manifest отсутствуют, создаются:
/// - .samp_engine/project.json;
/// - samp_engine.project.json;
/// - gamemodes/main.graph.json, только если его нет.
fn migrate_legacy_project_without_manifest(root: &Path) -> Result<Option<ProjectManifest>, String> {
    let canonical_root = canonical_project_root(root)?;

    // ------------------------------------------------------------------------
    // LEGACY PROJECT DETECTION
    // ------------------------------------------------------------------------

    let has_engine_marker =
        existing_project_file(&canonical_root, ".samp_engine/README.txt")?.is_some();

    let main_script_exists =
        existing_project_file(&canonical_root, "gamemodes/main.pwn")?.is_some();

    // Не превращаем произвольную папку в проект Samp Engine.
    if !has_engine_marker || !main_script_exists {
        return Ok(None);
    }

    // ------------------------------------------------------------------------
    // RESTORE PROJECT SETTINGS
    // ------------------------------------------------------------------------

    let name = canonical_root
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("Samp Project")
        .to_string();

    let mut settings = ProjectSettings::default();

    settings.include_paths = vec!["pawno/include".into(), "include".into(), "includes".into()];

    // ------------------------------------------------------------------------
    // RESTORE MANIFEST
    // ------------------------------------------------------------------------

    let generated_script = default_generated_script_path("gamemodes/main.pwn");

    let mut manifest = ProjectManifest {
        version: 1,
        name,
        created_at: now_iso(),

        main_script: "gamemodes/main.pwn".into(),

        generated_script: generated_script.clone(),

        generated_source_map: default_generated_source_map_path(&generated_script),

        generated_artifacts: None,

        visual_graph: "gamemodes/main.graph.json".into(),

        settings,
    };

    normalize_manifest_generated_script(&mut manifest)?;

    // ------------------------------------------------------------------------
    // BUILD RECOVERY TRANSACTION
    // ------------------------------------------------------------------------

    let mut writes: Vec<(String, Vec<u8>)> = Vec::with_capacity(3);

    // Создаём стандартный Graph только при его отсутствии.
    //
    // Если существующий Graph найден, он остаётся нетронутым.

    let graph_exists = existing_project_file(&canonical_root, &manifest.visual_graph)?.is_some();

    if !graph_exists {
        writes.push((
            manifest.visual_graph.clone(),
            include_str!("default_graph.json").as_bytes().to_vec(),
        ));
    }

    let manifest_content = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| format!("Не удалось сериализовать восстановленный Manifest: {error}"))?;

    writes.push((".samp_engine/project.json".into(), manifest_content.clone()));

    writes.push((PROJECT_FILE.into(), manifest_content));

    // ------------------------------------------------------------------------
    // ATOMIC INSTALL + POST-WRITE VALIDATION
    // ------------------------------------------------------------------------
    //
    // Если установка одной из копий Manifest завершится ошибкой,
    // транзакция восстановит исходное состояние.
    //
    // main.pwn никогда не входит в эту транзакцию.

    let graph_relative = manifest.visual_graph.clone();

    write_project_files_transactionally(&canonical_root, writes, || {
        for relative_path in [
            ".samp_engine/project.json",
            PROJECT_FILE,
            graph_relative.as_str(),
        ] {
            let path = resolve_project_file_path(&canonical_root, relative_path, false)?;

            if !path.is_file() {
                return Err(format!(
                    "После миграции отсутствует обязательный файл: {}",
                    path.display()
                ));
            }
        }

        Ok(())
    })?;

    Ok(Some(manifest))
}

/// Читает и десериализует одну копию Project Manifest.
fn read_project_manifest_file(path: &Path) -> Result<ProjectManifest, String> {
    let data = fs::read_to_string(path)
        .map_err(|error| format!("Не удалось прочитать Manifest {}: {error}", path.display()))?;

    serde_json::from_str(&data).map_err(|error| {
        format!(
            "Manifest {} повреждён или имеет неподдерживаемый формат: {error}",
            path.display()
        )
    })
}

pub fn open_project(root: &Path) -> Result<ProjectInfo, String> {
    let canonical_root = canonical_project_root(root)?;

    // ========================================================================
    // TRANSACTION RECOVERY
    // ========================================================================
    //
    // Перед чтением Manifest завершаем незаконченные операции записи.
    //
    // Это важно для случая, когда приложение завершилось во время
    // синхронизации Internal и Compatibility Manifest.
    //
    // Каталог .samp_engine не создаём без необходимости:
    // сначала проверяем наличие файлов транзакции.
    //

    let has_transaction_journal =
        existing_project_file(&canonical_root, GENERATED_ARTIFACT_TRANSACTION_FILE)?.is_some();

    let has_commit_marker =
        existing_project_file(&canonical_root, GENERATED_ARTIFACT_COMMIT_MARKER_FILE)?.is_some();

    if has_transaction_journal || has_commit_marker {
        recover_generated_artifact_transaction(&canonical_root)?;
    }

    // ========================================================================
    // MANIFEST DISCOVERY
    // ========================================================================

    let internal_manifest = existing_project_file(&canonical_root, ".samp_engine/project.json")?;

    let compatibility_manifest = existing_project_file(&canonical_root, PROJECT_FILE)?;

    // ========================================================================
    // MANIFEST LOADING AND RECOVERY
    // ========================================================================
    //
    // Приоритет:
    //
    // 1. Валидный Internal Manifest.
    // 2. Compatibility Manifest, если Internal повреждён.
    // 3. Compatibility Manifest, если Internal отсутствует.
    // 4. Legacy Project Recovery, если отсутствуют обе копии.
    //
    // Internal Manifest остаётся главным источником данных.
    //

    let mut manifest = match (
        internal_manifest.as_deref(),
        compatibility_manifest.as_deref(),
    ) {
        // Обе копии существуют.
        (Some(internal), Some(compatibility)) => {
            match read_project_manifest_file(internal) {
                // Internal Manifest валиден — используем его.
                Ok(manifest) => manifest,

                // Internal повреждён — пробуем Compatibility.
                Err(internal_error) => {
                    match read_project_manifest_file(compatibility) {
                        // Compatibility валиден — восстановим Internal
                        // при последующей синхронизации.
                        Ok(manifest) => manifest,

                        // Обе копии повреждены.
                        Err(compatibility_error) => {
                            return Err(format!(
                                "Обе копии Project Manifest повреждены.\n\
                                 Internal Manifest: {internal_error}\n\
                                 Compatibility Manifest: {compatibility_error}"
                            ));
                        }
                    }
                }
            }
        }

        // Присутствует только Internal Manifest.
        (Some(internal), None) => read_project_manifest_file(internal)?,

        // Присутствует только Compatibility Manifest.
        //
        // Это обычная ситуация при миграции старого проекта.
        (None, Some(compatibility)) => read_project_manifest_file(compatibility)?,

        // Обе копии отсутствуют — проверяем старый формат проекта.
        (None, None) => {
            if let Some(manifest) = migrate_legacy_project_without_manifest(&canonical_root)? {
                return Ok(ProjectInfo {
                    root: canonical_root.display().to_string(),
                    manifest,
                });
            }

            return Err(format!(
                "Не найден project.json / {} в {}. \
                 Папка не содержит Manifest и не распознана как старый \
                 проект Samp Engine.",
                PROJECT_FILE,
                canonical_root.display()
            ));
        }
    };

    // ========================================================================
    // LEGACY SETTINGS NORMALIZATION
    // ========================================================================
    //
    // Восстанавливаем настройки старых проектов.
    //

    if existing_project_file(&canonical_root, "pawno/pawncc.exe")?.is_some() {
        manifest.settings.pawncc_path = "pawno/pawncc.exe".into();
    }

    if manifest.settings.include_paths.is_empty() {
        manifest.settings.include_paths =
            vec!["pawno/include".into(), "include".into(), "includes".into()];
    }

    // ========================================================================
    // GENERATED ARTIFACT PATH MIGRATION
    // ========================================================================
    //
    // Старые проекты могут не содержать:
    // - generatedScript;
    // - generatedSourceMap.
    //
    // Восстанавливаем безопасные пути, не перезаписывая main_script.
    //

    normalize_manifest_generated_script(&mut manifest)?;

    // ========================================================================
    // MANIFEST SERIALIZATION
    // ========================================================================
    //
    // Создаём каноническое представление Manifest.
    //
    // Оно используется для сравнения обеих копий перед записью.
    //

    let expected_content = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| format!("Не удалось сериализовать Project Manifest: {error}"))?;

    // ========================================================================
    // MANIFEST SYNCHRONIZATION
    // ========================================================================
    //
    // Если хотя бы одна копия:
    // - отсутствует;
    // - повреждена;
    // - содержит устаревшие поля;
    // - отличается от главной копии;
    //
    // обе копии восстанавливаются через существующую транзакционную запись.
    //

    let matches_expected_content = |path: Option<&PathBuf>, label: &str| -> Result<bool, String> {
        let Some(path) = path else {
            return Ok(false);
        };

        match fs::read(path) {
            Ok(content) => Ok(content.as_slice() == expected_content.as_slice()),

            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),

            Err(error) => Err(format!(
                "Не удалось проверить {label} {}: {error}",
                path.display()
            )),
        }
    };

    let internal_is_valid =
        matches_expected_content(internal_manifest.as_ref(), "Internal Manifest")?;

    let compatibility_is_valid =
        matches_expected_content(compatibility_manifest.as_ref(), "Compatibility Manifest")?;

    if !internal_is_valid || !compatibility_is_valid {
        // save_manifest:
        // 1. Нормализует Manifest.
        // 2. Подготавливает обе копии.
        // 3. Записывает их транзакционно.
        // 4. Проверяет идентичность после записи.
        //
        // При ошибке транзакция восстанавливает предыдущие файлы.

        save_manifest(&canonical_root, &manifest)?;
    }

    // ========================================================================
    // PROJECT RESULT
    // ========================================================================

    Ok(ProjectInfo {
        root: canonical_root.display().to_string(),
        manifest,
    })
}

pub fn save_manifest(root: &Path, manifest: &ProjectManifest) -> Result<(), String> {
    let canonical_root = canonical_project_root(root)?;

    let mut manifest = manifest.clone();

    normalize_manifest_generated_script(&mut manifest)?;

    let serialized_manifest = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| format!("Не удалось сериализовать Project Manifest: {error}"))?;

    // Ожидаемое содержимое обеих копий.
    let expected_content = serialized_manifest.clone();

    // ------------------------------------------------------------------------
    // TRANSACTIONAL MANIFEST WRITE
    // ------------------------------------------------------------------------
    //
    // 1. .samp_engine/project.json
    // 2. samp_engine.project.json
    //
    // Обе записи проходят через общий Transaction Journal,
    // Commit Marker и Recovery.
    //
    // Если установка одной из копий завершается ошибкой,
    // предыдущие файлы восстанавливаются.
    //

    write_project_files_transactionally(
        &canonical_root,
        vec![
            (
                ".samp_engine/project.json".to_string(),
                serialized_manifest.clone(),
            ),
            (PROJECT_FILE.to_string(), serialized_manifest),
        ],
        || {
            let internal_path = canonical_root.join(".samp_engine/project.json");

            let compatibility_path = canonical_root.join(PROJECT_FILE);

            let internal_content = fs::read(&internal_path).map_err(|error| {
                format!("Не удалось проверить Internal Manifest после записи: {error}")
            })?;

            let compatibility_content = fs::read(&compatibility_path).map_err(|error| {
                format!("Не удалось проверить Compatibility Manifest после записи: {error}")
            })?;

            if internal_content.as_slice() != expected_content.as_slice()
                || compatibility_content.as_slice() != expected_content.as_slice()
            {
                return Err("Контрольная проверка Project Manifest не пройдена: \
                     обе копии должны содержать одинаковые данные"
                    .into());
            }

            Ok(())
        },
    )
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

// ============================================================================
// ATOMIC PROJECT FILE WRITE
// ============================================================================

static NEXT_ATOMIC_WRITE_ID: AtomicU64 = AtomicU64::new(1);

/// Записывает файл через временный файл в той же директории.
///
/// Последовательность:
/// 1. Создать уникальный временный файл.
/// 2. Записать содержимое и выполнить sync_all().
/// 3. Существующий файл временно переименовать в backup.
/// 4. Переместить временный файл на целевой путь.
/// 5. Удалить backup.
///
/// При ошибке установки выполняется попытка восстановить backup.
///
/// Это атомарная замена отдельного файла. Согласованность всего
/// набора обеспечивается дополнительными fingerprint в Manifest.
fn atomic_write_resolved_file(destination: &Path, content: &[u8]) -> Result<(), String> {
    let parent = destination.parent().ok_or_else(|| {
        format!(
            "Не удалось определить директорию файла: {}",
            destination.display()
        )
    })?;

    if !parent.is_dir() {
        return Err(format!(
            "Директория Generated Artifact отсутствует: {}",
            parent.display()
        ));
    }

    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Некорректное имя Generated Artifact".to_string())?;

    let write_id = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);

    let temporary = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        write_id
    ));

    let backup = parent.join(format!(
        ".{file_name}.{}.{}.bak",
        std::process::id(),
        write_id
    ));

    let mut temporary_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| {
            format!(
                "Не удалось создать временный файл {}: {error}",
                temporary.display()
            )
        })?;

    if let Err(error) = temporary_file
        .write_all(content)
        .and_then(|_| temporary_file.sync_all())
    {
        drop(temporary_file);
        let _ = fs::remove_file(&temporary);

        return Err(format!(
            "Не удалось записать временный файл {}: {error}",
            temporary.display()
        ));
    }

    drop(temporary_file);

    let had_destination = match fs::symlink_metadata(&destination) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                let _ = fs::remove_file(&temporary);

                return Err(format!(
                    "Целевой Generated Artifact не является обычным файлом: {}",
                    destination.display()
                ));
            }

            true
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,

        Err(error) => {
            let _ = fs::remove_file(&temporary);

            return Err(format!(
                "Не удалось проверить целевой файл {}: {error}",
                destination.display()
            ));
        }
    };

    if had_destination {
        if let Err(error) = fs::rename(&destination, &backup) {
            let _ = fs::remove_file(&temporary);

            return Err(format!(
                "Не удалось создать backup {}: {error}",
                destination.display()
            ));
        }
    }

    if let Err(error) = fs::rename(&temporary, &destination) {
        let restore_error = if had_destination {
            fs::rename(&backup, &destination).err()
        } else {
            None
        };

        let _ = fs::remove_file(&temporary);

        return Err(match restore_error {
            Some(restore_error) => format!(
                "Не удалось установить {}: {error}. \
                 Также не удалось восстановить backup: {restore_error}",
                destination.display()
            ),

            None => format!(
                "Не удалось установить Generated Artifact {}: {error}",
                destination.display()
            ),
        });
    }

    if had_destination {
        fs::remove_file(&backup).map_err(|error| {
            format!(
                "Файл обновлён, но backup {} не удалось удалить: {error}",
                backup.display()
            )
        })?;
    }

    Ok(())
}

// ============================================================================
// GENERATED ARTIFACT TRANSACTION JOURNAL
// ============================================================================

const GENERATED_ARTIFACT_TRANSACTION_FILE: &str =
    ".samp_engine/generated-artifacts.transaction.json";
const GENERATED_ARTIFACT_COMMIT_MARKER_FILE: &str =
    ".samp_engine/generated-artifacts.transaction.commit";

const GENERATED_ARTIFACT_COMMIT_MARKER_CONTENT: &[u8] = b"SAMP_ENGINE_GENERATED_ARTIFACT_COMMIT_V1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ProjectTransactionPhase {
    Prepared,
    Committed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectTransactionEntry {
    target: String,
    temporary: String,
    backup: String,
    had_destination: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectTransactionJournal {
    version: u32,
    phase: ProjectTransactionPhase,
    entries: Vec<ProjectTransactionEntry>,
}

// ============================================================================
// TRANSACTION PATHS
// ============================================================================

fn ensure_project_metadata_directory(root: &Path) -> Result<PathBuf, String> {
    let directory = root.join(".samp_engine");

    match fs::symlink_metadata(&directory) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(".samp_engine должна быть обычной директорией".into());
            }
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&directory)
                .map_err(|error| format!("Не удалось создать .samp_engine: {error}"))?;
        }

        Err(error) => {
            return Err(format!("Не удалось проверить .samp_engine: {error}"));
        }
    }

    Ok(directory)
}

fn transaction_relative_path(root: &Path, path: &Path) -> Result<String, String> {
    let relative = path.strip_prefix(root).map_err(|_| {
        format!(
            "Путь транзакции находится за пределами проекта: {}",
            path.display()
        )
    })?;

    relative.to_str().map(str::to_string).ok_or_else(|| {
        format!(
            "Путь транзакции содержит некорректные символы: {}",
            path.display()
        )
    })
}

fn transaction_journal_path(root: &Path) -> Result<PathBuf, String> {
    let canonical_root = canonical_project_root(root)?;

    ensure_project_metadata_directory(&canonical_root)?;

    resolve_project_file_path(&canonical_root, GENERATED_ARTIFACT_TRANSACTION_FILE, true)
}

// ============================================================================
// ATOMIC TRANSACTION MARKER FILES
// ============================================================================

fn transaction_commit_marker_path(root: &Path) -> Result<PathBuf, String> {
    let canonical_root = canonical_project_root(root)?;

    ensure_project_metadata_directory(&canonical_root)?;

    resolve_project_file_path(&canonical_root, GENERATED_ARTIFACT_COMMIT_MARKER_FILE, true)
}

/// Устанавливает новый Journal.
///
/// Journal создаётся один раз, до изменения оригинальных файлов.
/// Сначала полностью записывается временный файл, затем выполняется rename.
///
/// Существующий Journal никогда не перезаписывается:
/// сначала должен завершиться recovery предыдущей транзакции.
fn write_transaction_journal(
    root: &Path,
    journal: &ProjectTransactionJournal,
) -> Result<(), String> {
    let canonical_root = canonical_project_root(root)?;

    let journal_path = transaction_journal_path(&canonical_root)?;

    if transaction_file_exists(&journal_path)? {
        return Err("Нельзя создать новый Transaction Journal: предыдущий ещё существует".into());
    }

    let content = serde_json::to_vec_pretty(journal)
        .map_err(|error| format!("Не удалось сериализовать Transaction Journal: {error}"))?;

    let parent = journal_path
        .parent()
        .ok_or_else(|| "Не удалось определить директорию Transaction Journal".to_string())?;

    let write_id = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);

    let temporary = parent.join(format!(
        ".generated-artifacts-journal.{}.{}.tmp",
        std::process::id(),
        write_id
    ));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| format!("Не удалось создать временный Journal: {error}"))?;

    if let Err(error) = file.write_all(&content).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&temporary);

        return Err(format!(
            "Не удалось подготовить Transaction Journal: {error}"
        ));
    }

    drop(file);

    if let Err(error) = fs::rename(&temporary, &journal_path) {
        let _ = fs::remove_file(&temporary);

        return Err(format!(
            "Не удалось установить Transaction Journal: {error}"
        ));
    }

    Ok(())
}

/// Создаёт отдельный Commit Marker.
///
/// Marker появляется только после успешной установки всех файлов
/// и прохождения контрольной проверки.
///
/// До появления Marker любая незавершённая транзакция откатывается.
fn write_transaction_commit_marker(root: &Path) -> Result<(), String> {
    let marker_path = transaction_commit_marker_path(root)?;

    if transaction_file_exists(&marker_path)? {
        return Err("Commit Marker уже существует. Сначала требуется recovery".into());
    }

    let parent = marker_path
        .parent()
        .ok_or_else(|| "Не удалось определить директорию Commit Marker".to_string())?;

    let write_id = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);

    let temporary = parent.join(format!(
        ".generated-artifacts-commit.{}.{}.tmp",
        std::process::id(),
        write_id
    ));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| format!("Не удалось создать временный Commit Marker: {error}"))?;

    if let Err(error) = file
        .write_all(GENERATED_ARTIFACT_COMMIT_MARKER_CONTENT)
        .and_then(|_| file.sync_all())
    {
        drop(file);
        let _ = fs::remove_file(&temporary);

        return Err(format!("Не удалось подготовить Commit Marker: {error}"));
    }

    drop(file);

    if let Err(error) = fs::rename(&temporary, &marker_path) {
        let _ = fs::remove_file(&temporary);

        return Err(format!("Не удалось установить Commit Marker: {error}"));
    }

    Ok(())
}

/// Проверяет, подтверждена ли транзакция отдельным Commit Marker.
fn transaction_has_commit_marker(root: &Path) -> Result<bool, String> {
    let marker_path = transaction_commit_marker_path(root)?;

    if !transaction_file_exists(&marker_path)? {
        return Ok(false);
    }

    let content = fs::read(&marker_path)
        .map_err(|error| format!("Не удалось прочитать Commit Marker: {error}"))?;

    Ok(content == GENERATED_ARTIFACT_COMMIT_MARKER_CONTENT)
}

fn remove_transaction_commit_marker(root: &Path) -> Result<(), String> {
    let marker_path = transaction_commit_marker_path(root)?;

    remove_regular_transaction_file(&marker_path)
}

fn remove_transaction_journal(root: &Path) -> Result<(), String> {
    let canonical_root = canonical_project_root(root)?;

    let journal_path =
        resolve_project_file_path(&canonical_root, GENERATED_ARTIFACT_TRANSACTION_FILE, true)?;

    remove_regular_transaction_file(&journal_path)
}

// ============================================================================
// TRANSACTION FILE HELPERS
// ============================================================================

fn remove_regular_transaction_file(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(format!(
                    "Файл транзакции не является обычным файлом: {}",
                    path.display()
                ));
            }

            fs::remove_file(path).map_err(|error| {
                format!(
                    "Не удалось удалить файл транзакции {}: {error}",
                    path.display()
                )
            })
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),

        Err(error) => Err(format!(
            "Не удалось проверить файл транзакции {}: {error}",
            path.display()
        )),
    }
}

fn transaction_file_exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(format!(
                    "Путь транзакции не является обычным файлом: {}",
                    path.display()
                ));
            }

            Ok(true)
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),

        Err(error) => Err(format!(
            "Не удалось проверить файл транзакции {}: {error}",
            path.display()
        )),
    }
}

// ============================================================================
// TRANSACTION STAGING
// ============================================================================

struct StagedProjectWrite {
    destination: PathBuf,
    temporary: PathBuf,
    backup: PathBuf,

    had_destination: bool,
    backup_created: bool,
    installed: bool,
}

fn cleanup_staged_project_writes(staged: &[StagedProjectWrite]) {
    for entry in staged {
        let _ = remove_regular_transaction_file(&entry.temporary);
    }
}

// ============================================================================
// TRANSACTION ROLLBACK
// ============================================================================

/// Откатывает изменения в обратном порядке.
///
/// Приоритет:
/// 1. Удалить установленную новую версию.
/// 2. Вернуть оригинальный backup.
/// 3. Удалить оставшиеся временные файлы.
///
/// Ошибки восстановления не скрываются.
/// Journal остаётся на диске для повторного recovery.
fn rollback_project_writes(staged: &mut [StagedProjectWrite]) -> Vec<String> {
    let mut errors = Vec::new();

    for entry in staged.iter_mut().rev() {
        if entry.installed {
            match remove_regular_transaction_file(&entry.destination) {
                Ok(()) => {
                    entry.installed = false;
                }

                Err(error) => {
                    errors.push(error);
                }
            }
        }

        if entry.backup_created {
            match fs::rename(&entry.backup, &entry.destination) {
                Ok(()) => {
                    entry.backup_created = false;
                }

                Err(error) => {
                    errors.push(format!(
                        "Не удалось восстановить backup {}: {error}",
                        entry.destination.display()
                    ));
                }
            }
        }

        if let Err(error) = remove_regular_transaction_file(&entry.temporary) {
            errors.push(error);
        }
    }

    errors
}

fn transaction_failure_message(reason: String, rollback_errors: Vec<String>) -> String {
    if rollback_errors.is_empty() {
        return format!("Транзакция отменена. Предыдущая версия файлов восстановлена. {reason}");
    }

    format!(
        "Ошибка транзакции: {reason}. \
         Recovery Journal сохранён для повторного восстановления. \
         Ошибки rollback: {}",
        rollback_errors.join("; ")
    )
}

fn abort_project_transaction(
    root: &Path,
    journal_path: &Path,
    staged: &mut [StagedProjectWrite],
    reason: String,
) -> String {
    let mut rollback_errors = rollback_project_writes(staged);

    if rollback_errors.is_empty() {
        if let Err(error) = remove_transaction_commit_marker(root) {
            rollback_errors.push(error);
        }

        if rollback_errors.is_empty() {
            if let Err(error) = remove_regular_transaction_file(journal_path) {
                rollback_errors.push(error);
            }
        }
    }

    let _ = root;

    transaction_failure_message(reason, rollback_errors)
}

// ============================================================================
// TRANSACTION RECOVERY
// ============================================================================

/// Восстанавливает незавершённую транзакцию Generated Artifact Bundle.
///
/// Prepared:
/// - транзакция не была подтверждена;
/// - возвращаем прежние файлы из backup;
/// - удаляем новые файлы и временные данные.
///
/// Committed:
/// - транзакция уже прошла проверку;
/// - новые файлы сохраняем;
/// - удаляем оставшиеся backup/temp.
///
/// Функция идемпотентна: повторный запуск после частичного recovery
/// безопасен.
pub fn recover_generated_artifact_transaction(root: &Path) -> Result<(), String> {
    let canonical_root = canonical_project_root(root)?;

    let metadata_dir = canonical_root.join(".samp_engine");

    match fs::symlink_metadata(&metadata_dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(".samp_engine должна быть обычной директорией".into());
            }
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(());
        }

        Err(error) => {
            return Err(format!("Не удалось проверить .samp_engine: {error}"));
        }
    }

    let journal_candidate = canonical_root.join(GENERATED_ARTIFACT_TRANSACTION_FILE);

    // ------------------------------------------------------------------------
    // JOURNAL DISCOVERY
    // ------------------------------------------------------------------------

    let journal_path = match fs::symlink_metadata(&journal_candidate) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err("Transaction Journal должен быть обычным файлом".into());
            }

            resolve_project_file_path(&canonical_root, GENERATED_ARTIFACT_TRANSACTION_FILE, false)?
        }

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // Journal уже удалён, но приложение могло завершиться
            // до удаления Commit Marker.
            //
            // Такой Marker больше не подтверждает никакую активную
            // транзакцию и должен быть безопасно очищен.

            let marker_path = transaction_commit_marker_path(&canonical_root)?;

            if transaction_file_exists(&marker_path)? {
                if !transaction_has_commit_marker(&canonical_root)? {
                    return Err(
                        "Обнаружен Commit Marker без Journal с некорректным содержимым".into(),
                    );
                }

                remove_transaction_commit_marker(&canonical_root)?;
            }

            return Ok(());
        }

        Err(error) => {
            return Err(format!("Не удалось проверить Transaction Journal: {error}"));
        }
    };

    let journal_content = fs::read(&journal_path)
        .map_err(|error| format!("Не удалось прочитать Transaction Journal: {error}"))?;

    let journal: ProjectTransactionJournal =
        serde_json::from_slice(&journal_content).map_err(|error| {
            format!(
                "Transaction Journal повреждён. \
                 Автоматическое восстановление остановлено: {error}"
            )
        })?;

    if journal.version != 1 {
        return Err(format!(
            "Неподдерживаемая версия Transaction Journal: {}",
            journal.version
        ));
    }

    if journal.entries.is_empty() {
        return Err("Transaction Journal не содержит записей".into());
    }

    // ------------------------------------------------------------------------
    // COMMITTED TRANSACTION
    // ------------------------------------------------------------------------
    //
    // Commit marker уже записан.
    // Новые файлы не откатываются.
    //

    let committed = journal.phase == ProjectTransactionPhase::Committed
        || transaction_has_commit_marker(&canonical_root)?;

    if committed {
        for entry in &journal.entries {
            let temporary = resolve_project_file_path(&canonical_root, &entry.temporary, true)?;

            let backup = resolve_project_file_path(&canonical_root, &entry.backup, true)?;

            remove_regular_transaction_file(&temporary)?;
            remove_regular_transaction_file(&backup)?;
        }

        remove_transaction_journal(&canonical_root)?;

        remove_transaction_commit_marker(&canonical_root)?;

        return Ok(());
    }

    // ------------------------------------------------------------------------
    // PREPARED TRANSACTION
    // ------------------------------------------------------------------------
    //
    // Commit marker отсутствует.
    // Поэтому возвращаем предыдущую версию.
    //

    for entry in journal.entries.iter().rev() {
        let destination = resolve_project_file_path(&canonical_root, &entry.target, true)?;

        let temporary = resolve_project_file_path(&canonical_root, &entry.temporary, true)?;

        let backup = resolve_project_file_path(&canonical_root, &entry.backup, true)?;

        let backup_exists = transaction_file_exists(&backup)?;

        if backup_exists {
            // Старый файл уже перемещён в backup.
            // Убираем возможную новую версию и возвращаем оригинал.

            remove_regular_transaction_file(&destination)?;

            fs::rename(&backup, &destination).map_err(|error| {
                format!(
                    "Не удалось восстановить {} из backup: {error}",
                    destination.display()
                )
            })?;
        } else if !entry.had_destination {
            // До транзакции файла не существовало.
            // Значит, если он появился, это новая версия транзакции.

            remove_regular_transaction_file(&destination)?;
        } else {
            // Старый файл должен остаться на прежнем месте,
            // если операция backup ещё не успела выполниться.

            if !transaction_file_exists(&destination)? {
                return Err(format!(
                    "Невозможно восстановить {}: отсутствуют и оригинал, и backup",
                    destination.display()
                ));
            }
        }

        remove_regular_transaction_file(&temporary)?;
    }

    remove_transaction_commit_marker(&canonical_root)?;

    remove_transaction_journal(&canonical_root)?;

    Ok(())
}

// ============================================================================
// TRANSACTIONAL PROJECT FILE WRITE
// ============================================================================

/// Основной интерфейс транзакционной записи.
fn write_project_files_transactionally<F>(
    root: &Path,
    writes: Vec<(String, Vec<u8>)>,
    verify: F,
) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String>,
{
    write_project_files_transactionally_with_hook(root, writes, None, verify)
}

/// Внутренняя реализация транзакционной записи.
///
/// fail_after_installs применяется только регрессионными тестами.
fn write_project_files_transactionally_with_hook<F>(
    root: &Path,
    writes: Vec<(String, Vec<u8>)>,
    fail_after_installs: Option<usize>,
    verify: F,
) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String>,
{
    if writes.is_empty() {
        return Err("Транзакция не содержит файлов".into());
    }

    let canonical_root = canonical_project_root(root)?;

    // На случай предыдущей ошибки, не давшей завершить recovery.
    recover_generated_artifact_transaction(&canonical_root)?;

    let journal_path = transaction_journal_path(&canonical_root)?;

    let mut staged = Vec::<StagedProjectWrite>::with_capacity(writes.len());

    let mut journal_entries = Vec::<ProjectTransactionEntry>::with_capacity(writes.len());

    let mut path_identities = Vec::<String>::with_capacity(writes.len());

    // ------------------------------------------------------------------------
    // PHASE 1 — PREFLIGHT + STAGING
    // ------------------------------------------------------------------------
    //
    // Ни один оригинальный файл на этом этапе не изменяется.
    //

    for (relative_path, content) in writes {
        let identity = project_path_identity(&relative_path);

        if path_identities.contains(&identity) {
            cleanup_staged_project_writes(&staged);

            return Err(format!("Повторный путь в транзакции: {relative_path}"));
        }

        path_identities.push(identity);

        let destination = match resolve_project_file_path(&canonical_root, &relative_path, true) {
            Ok(path) => path,

            Err(error) => {
                cleanup_staged_project_writes(&staged);
                return Err(error);
            }
        };

        let parent = match destination.parent() {
            Some(parent) if parent.is_dir() => parent,

            _ => {
                cleanup_staged_project_writes(&staged);

                return Err(format!(
                    "Директория файла отсутствует: {}",
                    destination.display()
                ));
            }
        };

        let file_name = match destination.file_name().and_then(|name| name.to_str()) {
            Some(name) => name,

            None => {
                cleanup_staged_project_writes(&staged);

                return Err(format!("Некорректное имя файла: {}", destination.display()));
            }
        };

        let had_destination = match fs::symlink_metadata(&destination) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.is_file() {
                    cleanup_staged_project_writes(&staged);

                    return Err(format!(
                        "Целевой путь не является обычным файлом: {}",
                        destination.display()
                    ));
                }

                true
            }

            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,

            Err(error) => {
                cleanup_staged_project_writes(&staged);

                return Err(format!(
                    "Не удалось проверить {}: {error}",
                    destination.display()
                ));
            }
        };

        let write_id = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);

        let temporary = parent.join(format!(
            ".{file_name}.{}.{}.txn",
            std::process::id(),
            write_id
        ));

        let backup = parent.join(format!(
            ".{file_name}.{}.{}.bak",
            std::process::id(),
            write_id
        ));

        let temporary_relative = match transaction_relative_path(&canonical_root, &temporary) {
            Ok(path) => path,

            Err(error) => {
                cleanup_staged_project_writes(&staged);
                return Err(error);
            }
        };

        let backup_relative = match transaction_relative_path(&canonical_root, &backup) {
            Ok(path) => path,

            Err(error) => {
                cleanup_staged_project_writes(&staged);
                return Err(error);
            }
        };

        let entry = StagedProjectWrite {
            destination: destination.clone(),
            temporary: temporary.clone(),
            backup: backup.clone(),

            had_destination,
            backup_created: false,
            installed: false,
        };

        // Регистрируем temp до записи.
        staged.push(entry);

        let mut temporary_file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => file,

            Err(error) => {
                cleanup_staged_project_writes(&staged);

                return Err(format!(
                    "Не удалось создать временный файл {}: {error}",
                    temporary.display()
                ));
            }
        };

        if let Err(error) = temporary_file
            .write_all(&content)
            .and_then(|_| temporary_file.sync_all())
        {
            drop(temporary_file);

            cleanup_staged_project_writes(&staged);

            return Err(format!(
                "Не удалось подготовить {}: {error}",
                destination.display()
            ));
        }

        drop(temporary_file);

        journal_entries.push(ProjectTransactionEntry {
            target: relative_path,
            temporary: temporary_relative,
            backup: backup_relative,
            had_destination,
        });
    }

    // ------------------------------------------------------------------------
    // PHASE 2 — WRITE PREPARED JOURNAL
    // ------------------------------------------------------------------------
    //
    // Journal должен существовать до первого перемещения оригинала.
    //

    let journal = ProjectTransactionJournal {
        version: 1,
        phase: ProjectTransactionPhase::Prepared,
        entries: journal_entries,
    };

    if let Err(error) = write_transaction_journal(&canonical_root, &journal) {
        cleanup_staged_project_writes(&staged);
        return Err(error);
    }

    // ------------------------------------------------------------------------
    // PHASE 3 — BACKUP ORIGINAL FILES
    // ------------------------------------------------------------------------

    for index in 0..staged.len() {
        if !staged[index].had_destination {
            continue;
        }

        let destination = staged[index].destination.clone();
        let backup = staged[index].backup.clone();

        if let Err(error) = fs::rename(&destination, &backup) {
            let reason = format!(
                "Не удалось создать backup {}: {error}",
                destination.display()
            );

            let message =
                abort_project_transaction(&canonical_root, &journal_path, &mut staged, reason);

            return Err(message);
        }

        staged[index].backup_created = true;
    }

    // ------------------------------------------------------------------------
    // PHASE 4 — INSTALL NEW FILES
    // ------------------------------------------------------------------------

    let mut installed_count = 0usize;

    for index in 0..staged.len() {
        let temporary = staged[index].temporary.clone();
        let destination = staged[index].destination.clone();

        if let Err(error) = fs::rename(&temporary, &destination) {
            let reason = format!("Не удалось установить {}: {error}", destination.display());

            let message =
                abort_project_transaction(&canonical_root, &journal_path, &mut staged, reason);

            return Err(message);
        }

        staged[index].installed = true;
        installed_count += 1;

        if fail_after_installs == Some(installed_count) {
            let message = abort_project_transaction(
                &canonical_root,
                &journal_path,
                &mut staged,
                format!("Тестовый отказ после установки {installed_count} файла"),
            );

            return Err(message);
        }
    }

    // ------------------------------------------------------------------------
    // PHASE 5 — POST-WRITE VERIFICATION
    // ------------------------------------------------------------------------

    if let Err(error) = verify() {
        let message = abort_project_transaction(
            &canonical_root,
            &journal_path,
            &mut staged,
            format!("Контрольная проверка не пройдена: {error}"),
        );

        return Err(message);
    }

    // ------------------------------------------------------------------------
    // PHASE 6 — COMMIT MARKER
    // ------------------------------------------------------------------------
    //
    // Journal остаётся в состоянии Prepared.
    //
    // Отдельный marker создаётся атомарно через temp + rename.
    // Если процесс завершится до установки marker — Recovery откатит Bundle.
    // Если marker уже установлен — Recovery сохранит новую версию.
    //

    if let Err(error) = write_transaction_commit_marker(&canonical_root) {
        let message = abort_project_transaction(
            &canonical_root,
            &journal_path,
            &mut staged,
            format!("Не удалось зафиксировать Commit Marker: {error}"),
        );

        return Err(message);
    }

    // ------------------------------------------------------------------------
    // PHASE 7 — CLEANUP
    // ------------------------------------------------------------------------
    //
    // Порядок критически важен:
    //
    // 1. Удаляем backup и временные файлы.
    // 2. Удаляем Journal.
    // 3. Удаляем Commit Marker.
    //
    // Если приложение завершится между шагами 2 и 3,
    // следующий Recovery обнаружит orphan Marker и удалит его.
    //
    // Если Journal не удалось удалить, Marker оставляем:
    // Recovery должен увидеть подтверждённую транзакцию.
    //

    let mut cleanup_failed = false;

    for entry in &staged {
        if let Err(error) = remove_regular_transaction_file(&entry.backup) {
            cleanup_failed = true;
            eprintln!("{error}");
        }

        if let Err(error) = remove_regular_transaction_file(&entry.temporary) {
            cleanup_failed = true;
            eprintln!("{error}");
        }
    }

    if !cleanup_failed {
        match remove_transaction_journal(&canonical_root) {
            Ok(()) => {
                // Journal уже удалён. Если процесс завершится
                // до удаления Marker, его уберёт следующий Recovery.

                if let Err(error) = remove_transaction_commit_marker(&canonical_root) {
                    eprintln!("Commit Marker будет очищен при следующем Recovery: {error}");
                }
            }

            Err(error) => {
                // Не удаляем Marker, пока Journal существует.
                eprintln!("Не удалось завершить очистку Journal: {error}");
            }
        }
    }

    Ok(())
}

// ============================================================================
// GENERATED ARTIFACT BUNDLE SAVE
// ============================================================================

/// Сохраняет Graph, Generated Pawn, SourceMap и оба Manifest
/// как одну транзакцию.
///
/// Список файлов:
/// 1. Visual Graph.
/// 2. Generated Pawn.
/// 3. Generated SourceMap.
/// 4. Internal Project Manifest.
/// 5. Root Compatibility Manifest.
///
/// При ошибке до commit marker выполняется rollback.
/// После commit marker новая версия считается подтверждённой.
pub fn save_generated_artifact_bundle(
    root: &Path,
    graph_content: &str,
    generated_source: &PawnGeneratedSource,
) -> Result<GeneratedArtifactsValidation, String> {
    // Восстанавливаем незавершённую предыдущую транзакцию,
    // если она осталась от сбоя или предыдущей ошибки.
    recover_generated_artifact_transaction(root)?;

    let info = open_project(root)?;

    let canonical_root = PathBuf::from(&info.root);

    let mut manifest = info.manifest;

    normalize_manifest_generated_script(&mut manifest)?;

    // ------------------------------------------------------------------------
    // SERIALIZE SOURCE MAP
    // ------------------------------------------------------------------------

    let source_map_content = serde_json::to_string_pretty(&generated_source.source_map)
        .map_err(|error| format!("Не удалось сериализовать SourceMap: {error}"))?;

    let parsed_source_map: serde_json::Value =
        serde_json::from_str::<serde_json::Value>(&source_map_content)
            .map_err(|error| format!("Некорректный SourceMap JSON: {error}"))?;

    if !parsed_source_map.is_array() {
        return Err("Generated SourceMap должен содержать JSON Array".into());
    }

    // ------------------------------------------------------------------------
    // NEXT REVISION
    // ------------------------------------------------------------------------

    let revision = manifest
        .generated_artifacts
        .as_ref()
        .map(|state| state.revision)
        .unwrap_or(0)
        .saturating_add(1);

    let artifact_state = GeneratedArtifactsState {
        revision,

        graph_fingerprint: artifact_fingerprint("visual-graph", graph_content.as_bytes()),

        source_fingerprint: artifact_fingerprint(
            "generated-pawn",
            generated_source.code.as_bytes(),
        ),

        source_map_fingerprint: artifact_fingerprint(
            "generated-source-map",
            source_map_content.as_bytes(),
        ),

        committed_at: now_iso(),
    };

    manifest.generated_artifacts = Some(artifact_state);

    // ------------------------------------------------------------------------
    // SERIALIZE MANIFEST
    // ------------------------------------------------------------------------

    let manifest_content = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| format!("Не удалось сериализовать Project Manifest: {error}"))?;

    // ------------------------------------------------------------------------
    // BUILD TRANSACTION
    // ------------------------------------------------------------------------

    let writes = vec![
        (
            manifest.visual_graph.clone(),
            graph_content.as_bytes().to_vec(),
        ),
        (
            manifest.generated_script.clone(),
            generated_source.code.as_bytes().to_vec(),
        ),
        (
            manifest.generated_source_map.clone(),
            source_map_content.into_bytes(),
        ),
        (
            ".samp_engine/project.json".to_string(),
            manifest_content.clone(),
        ),
        (PROJECT_FILE.to_string(), manifest_content),
    ];

    // ------------------------------------------------------------------------
    // TRANSACTION + VALIDATION
    // ------------------------------------------------------------------------

    let mut verified_validation = None;

    write_project_files_transactionally(&canonical_root, writes, || {
        // Проверяем файлы текущей транзакции напрямую.
        // Важно: здесь запрещено вызывать open_project(),
        // потому что он запускает Recovery текущего Prepared Journal.
        let validation = validate_generated_artifacts_for_manifest(
            &canonical_root,
            &manifest,
            None,
            None,
        )?;

        if validation.status != "current" {
            return Err(format!(
                "Generated Artifact Bundle не прошёл контрольную проверку: {:?}",
                validation.mismatches
            ));
        }

        verified_validation = Some(validation);

        Ok(())
    })?;

    verified_validation
        .ok_or_else(|| "Транзакция завершилась без результата проверки Bundle".into())
}

// ============================================================================
// GENERATED ARTIFACT BUNDLE VALIDATION
// ============================================================================

/// Проверяет актуальность сохранённых Generated Artifacts.
///
/// Обычный внешний вызов сначала открывает проект.
/// Это допустимо, поскольку активная транзакция уже завершена
/// или должна быть восстановлена перед чтением Manifest.
pub fn validate_generated_artifacts(
    root: &Path,
    expected_source_rel: Option<&str>,
    expected_source: Option<&PawnGeneratedSource>,
) -> Result<GeneratedArtifactsValidation, String> {
    let info = open_project(root)?;

    let canonical_root = PathBuf::from(&info.root);

    validate_generated_artifacts_for_manifest(
        &canonical_root,
        &info.manifest,
        expected_source_rel,
        expected_source,
    )
}

/// Проверяет Generated Artifact Bundle по уже известному Manifest.
///
/// КРИТИЧЕСКИ ВАЖНО:
/// - не вызывает open_project();
/// - не запускает Transaction Recovery;
/// - не изменяет Manifest;
/// - только читает файлы и сравнивает fingerprints.
///
/// Используется внутри write_project_files_transactionally(),
/// когда новая версия файлов уже установлена, но транзакция
/// ещё не получила Commit Marker.
fn validate_generated_artifacts_for_manifest(
    root: &Path,
    manifest: &ProjectManifest,
    expected_source_rel: Option<&str>,
    expected_source: Option<&PawnGeneratedSource>,
) -> Result<GeneratedArtifactsValidation, String> {
    let canonical_root = canonical_project_root(root)?;

    let Some(state) = manifest.generated_artifacts.clone() else {
        return Ok(GeneratedArtifactsValidation {
            status: "untracked".into(),
            revision: None,
            mismatches: vec!["manifest.generated_artifacts".into()],
            state: None,
        });
    };

    // ========================================================================
    // READ ARTIFACTS
    // ========================================================================

    let mut mismatches = Vec::new();

    let graph_content = match read_project_text(
        &canonical_root,
        &manifest.visual_graph,
    ) {
        Ok(content) => Some(content),

        Err(_) => {
            mismatches.push("visualGraph".into());
            None
        }
    };

    let source_content = match read_project_text(
        &canonical_root,
        &manifest.generated_script,
    ) {
        Ok(content) => Some(content),

        Err(_) => {
            mismatches.push("generatedScript".into());
            None
        }
    };

    let source_map_content = match read_project_text(
        &canonical_root,
        &manifest.generated_source_map,
    ) {
        Ok(content) => Some(content),

        Err(_) => {
            mismatches.push("sourceMap".into());
            None
        }
    };

    // Если хотя бы один артефакт отсутствует, дальнейшая
    // проверка fingerprints невозможна.
    let (graph_content, source_content, source_map_content) = match (
        graph_content,
        source_content,
        source_map_content,
    ) {
        (Some(graph), Some(source), Some(source_map)) => {
            (graph, source, source_map)
        }

        _ => {
            return Ok(GeneratedArtifactsValidation {
                status: "missing".into(),
                revision: Some(state.revision),
                mismatches,
                state: Some(state),
            });
        }
    };

    // ========================================================================
    // FINGERPRINT VALIDATION
    // ========================================================================

    if artifact_fingerprint(
        "visual-graph",
        graph_content.as_bytes(),
    ) != state.graph_fingerprint
    {
        mismatches.push("visualGraph".into());
    }

    if artifact_fingerprint(
        "generated-pawn",
        source_content.as_bytes(),
    ) != state.source_fingerprint
    {
        mismatches.push("generatedScript".into());
    }

    if artifact_fingerprint(
        "generated-source-map",
        source_map_content.as_bytes(),
    ) != state.source_map_fingerprint
    {
        mismatches.push("sourceMap".into());
    }

    // ========================================================================
    // SOURCE MAP JSON VALIDATION
    // ========================================================================

    let source_map_value: Option<serde_json::Value> =
        match serde_json::from_str::<serde_json::Value>(&source_map_content) {
            Ok(value) if value.is_array() => Some(value),

            _ => {
                mismatches.push("sourceMap.invalidJson".into());
                None
            }
        };

    // ========================================================================
    // COMPILER EXPECTED SOURCE VALIDATION
    // ========================================================================

    if let Some(expected_source_rel) = expected_source_rel {
        if project_path_identity(expected_source_rel)
            != project_path_identity(&manifest.generated_script)
        {
            mismatches.push("generatedScript.path".into());
        }
    }

    if let Some(expected_source) = expected_source {
        if source_content != expected_source.code {
            mismatches.push("generatedScript.payload".into());
        }

        let expected_map = serde_json::to_value(
            &expected_source.source_map,
        )
        .map_err(|error| {
            format!(
                "Не удалось проверить SourceMap payload: {error}"
            )
        })?;

        if source_map_value.as_ref() != Some(&expected_map) {
            mismatches.push("sourceMap.payload".into());
        }
    }

    // ========================================================================
    // RESULT
    // ========================================================================

    let status = if mismatches.is_empty() {
        "current"
    } else {
        "stale"
    };

    Ok(GeneratedArtifactsValidation {
        status: status.into(),
        revision: Some(state.revision),
        mismatches,
        state: Some(state),
    })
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
    use super::{
        open_project, recover_generated_artifact_transaction, save_generated_artifact_bundle,
        save_manifest, validate_generated_artifacts, write_project_files_transactionally,
        write_project_files_transactionally_with_hook, write_transaction_commit_marker,
        write_transaction_journal, ProjectManifest, ProjectSettings, ProjectTransactionEntry,
        ProjectTransactionJournal, ProjectTransactionPhase, PROJECT_FILE,
    };

    use crate::visual::compiler::backend::{PawnGeneratedSource, PawnSourceMapping};

    use crate::visual::compiler::ir::OperationId;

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

            generated_artifacts: None,
        }
    }

    // ------------------------------------------------------------------------
    // GENERATED ARTIFACT FIXTURES
    // ------------------------------------------------------------------------

    fn sample_generated_source() -> PawnGeneratedSource {
        let graph_id = "graph_main".to_string();
        let node_id = "node_main".to_string();

        PawnGeneratedSource {
            code: concat!("// Generated by Samp Engine\n", "main() {}\n",).to_string(),

            source_map: vec![PawnSourceMapping {
                generated_line_start: 2,
                generated_line_end: 2,

                operation_id: OperationId {
                    graph_id: graph_id.clone(),
                    node_id: node_id.clone(),
                    ordinal: 0,
                },

                source_graph_id: graph_id,
                source_node_id: node_id,
            }],
        }
    }

    fn prepare_generated_artifact_project() -> PathBuf {
        let root = temp_project_root();

        fs::create_dir_all(root.join("gamemodes")).unwrap();

        save_manifest(&root, &sample_manifest()).unwrap();

        root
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

        manifest.generated_source_map = "../outside.source-map.json".into();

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

        value.as_object_mut().unwrap().remove("generated_script");

        value
            .as_object_mut()
            .unwrap()
            .remove("generated_source_map");

        fs::write(
            root.join(".samp_engine/project.json"),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();

        let opened = open_project(&root).expect("Старый manifest должен открываться");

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

        let internal = fs::read(root.join(".samp_engine/project.json")).unwrap();
        let compatibility = fs::read(root.join(PROJECT_FILE)).unwrap();

        assert_eq!(
            internal, compatibility,
            "Миграция должна сохраняться одновременно в обе копии Manifest"
        );

        let persisted: ProjectManifest = serde_json::from_slice(&internal).unwrap();

        assert_eq!(
            persisted.generated_script,
            "gamemodes/main.rust-generated.pwn"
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

    #[test]
    fn commits_and_validates_generated_artifact_bundle() {
        let root = prepare_generated_artifact_project();

        let generated_source = sample_generated_source();

        let graph_content = r#"{"version":1,"graphs":[]}"#;

        let saved = save_generated_artifact_bundle(&root, graph_content, &generated_source)
            .expect("Bundle должен успешно сохраниться");

        assert_eq!(saved.status, "current");
        assert_eq!(saved.revision, Some(1));

        assert!(
            !root
                .join(".samp_engine/generated-artifacts.transaction.commit")
                .exists(),
            "После завершённого Commit Marker должен быть удалён"
        );

        assert!(
            !root
                .join(".samp_engine/generated-artifacts.transaction.json")
                .exists(),
            "После завершённого Commit Journal должен быть удалён"
        );

        let validation = validate_generated_artifacts(&root, None, None).unwrap();

        assert_eq!(validation.status, "current");
        assert_eq!(validation.revision, Some(1));

        assert!(root.join("gamemodes/main.graph.json").is_file());

        assert!(root.join("gamemodes/main.rust-generated.pwn").is_file());

        assert!(root
            .join("gamemodes/main.rust-generated.source-map.json")
            .is_file());

        fs::remove_dir_all(root).unwrap();
    }

    // ------------------------------------------------------------------------
    // TRANSACTION ROLLBACK
    // ------------------------------------------------------------------------

    #[test]
    fn rolls_back_all_files_after_partial_bundle_installation() {
        let root = prepare_generated_artifact_project();

        let original_source = sample_generated_source();

        let original_graph = r#"{"version":1,"graphs":[]}"#;

        // Сначала создаём корректную исходную revision.
        save_generated_artifact_bundle(&root, original_graph, &original_source)
            .expect("Исходный Bundle должен сохраниться");

        let graph_path = root.join("gamemodes/main.graph.json");

        let source_path = root.join("gamemodes/main.rust-generated.pwn");

        let original_graph_bytes = fs::read(&graph_path).unwrap();

        let original_source_bytes = fs::read(&source_path).unwrap();

        // Подготавливаем две новые версии файлов.
        let writes = vec![
            (
                "gamemodes/main.graph.json".to_string(),
                br#"{"version":1,"graphs":[{"id":"new"}]}"#.to_vec(),
            ),
            (
                "gamemodes/main.rust-generated.pwn".to_string(),
                b"// New generated source\nmain() {}\n".to_vec(),
            ),
        ];

        // Принудительно ломаем транзакцию сразу после установки
        // первого нового файла.
        //
        // Второй файл уже имеет backup, но ещё не установлен.
        // Оба оригинала должны быть возвращены.
        let result =
            write_project_files_transactionally_with_hook(&root, writes, Some(1), || Ok(()));

        assert!(
            result.is_err(),
            "Тестовая ошибка должна прервать транзакцию"
        );

        assert_eq!(
            fs::read(&graph_path).unwrap(),
            original_graph_bytes,
            "Graph должен вернуться к предыдущей версии"
        );

        assert_eq!(
            fs::read(&source_path).unwrap(),
            original_source_bytes,
            "Generated Pawn должен вернуться к предыдущей версии"
        );

        // После rollback старые fingerprints должны снова совпадать.
        let validation = validate_generated_artifacts(&root, None, None)
            .expect("Проверка восстановленного Bundle должна выполниться");

        assert_eq!(
            validation.status, "current",
            "После rollback исходный Bundle должен оставаться current"
        );

        // Не должно остаться transaction temp-файлов.
        let game_modes = fs::read_dir(root.join("gamemodes")).unwrap();

        for entry in game_modes {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();

            assert!(
                !name.ends_with(".txn"),
                "После rollback не должен оставаться temp: {name}"
            );
        }

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detects_generated_artifact_changes_after_commit() {
        let root = prepare_generated_artifact_project();

        let generated_source = sample_generated_source();

        save_generated_artifact_bundle(&root, r#"{"version":1,"graphs":[]}"#, &generated_source)
            .unwrap();

        fs::write(
            root.join("gamemodes/main.rust-generated.pwn"),
            "// Manually modified Pawn\nmain() {}\n",
        )
        .unwrap();

        let validation = validate_generated_artifacts(&root, None, None).unwrap();

        assert_eq!(validation.status, "stale");

        assert!(validation
            .mismatches
            .contains(&"generatedScript".to_string()));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detects_missing_generated_source_map_after_commit() {
        let root = prepare_generated_artifact_project();

        let generated_source = sample_generated_source();

        save_generated_artifact_bundle(&root, r#"{"version":1,"graphs":[]}"#, &generated_source)
            .unwrap();

        fs::remove_file(root.join("gamemodes/main.rust-generated.source-map.json")).unwrap();

        let validation = validate_generated_artifacts(&root, None, None).unwrap();

        assert_eq!(validation.status, "missing");

        assert!(validation.mismatches.contains(&"sourceMap".to_string()));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_source_map_payload_from_another_revision() {
        let root = prepare_generated_artifact_project();

        let committed_source = sample_generated_source();

        save_generated_artifact_bundle(&root, r#"{"version":1,"graphs":[]}"#, &committed_source)
            .unwrap();

        let mut another_revision = committed_source.clone();

        another_revision.source_map[0].source_node_id = "node_from_another_revision".into();

        another_revision.source_map[0].operation_id.node_id = "node_from_another_revision".into();

        let validation = validate_generated_artifacts(
            &root,
            Some("gamemodes/main.rust-generated.pwn"),
            Some(&another_revision),
        )
        .unwrap();

        assert_eq!(validation.status, "stale");

        assert!(validation
            .mismatches
            .contains(&"sourceMap.payload".to_string()));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rolls_back_bundle_when_post_write_validation_fails() {
        let root = prepare_generated_artifact_project();

        let original_source = sample_generated_source();

        save_generated_artifact_bundle(&root, r#"{"version":1,"graphs":[]}"#, &original_source)
            .unwrap();

        let tracked_paths = [
            "gamemodes/main.graph.json",
            "gamemodes/main.rust-generated.pwn",
            "gamemodes/main.rust-generated.source-map.json",
            ".samp_engine/project.json",
            PROJECT_FILE,
        ];

        let original_contents: Vec<Vec<u8>> = tracked_paths
            .iter()
            .map(|relative_path| fs::read(root.join(relative_path)).unwrap())
            .collect();

        let writes = tracked_paths
            .iter()
            .map(|relative_path| (relative_path.to_string(), b"invalid replacement".to_vec()))
            .collect();

        // Все файлы устанавливаются, но финальная проверка
        // намеренно завершается ошибкой.
        let result = write_project_files_transactionally(&root, writes, || {
            Err("Тестовая ошибка проверки Bundle".into())
        });

        assert!(
            result.is_err(),
            "Ошибка проверки должна отменить транзакцию"
        );

        // Все пять файлов обязаны вернуться к исходному содержимому.
        for (index, relative_path) in tracked_paths.iter().enumerate() {
            let restored = fs::read(root.join(relative_path)).unwrap();

            assert_eq!(
                restored, original_contents[index],
                "Файл {relative_path} не восстановлен"
            );
        }

        // Bundle снова должен быть полностью актуальным.
        let validation = validate_generated_artifacts(&root, None, None).unwrap();

        assert_eq!(validation.status, "current");

        fs::remove_dir_all(root).unwrap();
    }

    // ------------------------------------------------------------------------
    // CRASH RECOVERY
    // ------------------------------------------------------------------------

    #[test]
    fn recovers_prepared_transaction_after_simulated_crash() {
        let root = prepare_generated_artifact_project();

        let generated_source = sample_generated_source();

        let original_graph = r#"{"version":1,"graphs":[]}"#;

        // Создаём исходный подтверждённый Bundle.
        save_generated_artifact_bundle(&root, original_graph, &generated_source).unwrap();

        let graph_path = root.join("gamemodes/main.graph.json");

        let backup_path = root.join("gamemodes/.main.graph.recovery.bak");

        let temporary_path = root.join("gamemodes/.main.graph.recovery.txn");

        let original_graph_bytes = fs::read(&graph_path).unwrap();

        // Моделируем момент сбоя:
        //
        // 1. Старый Graph уже перемещён в backup.
        // 2. Новый Graph уже установлен.
        // 3. Transaction Journal всё ещё Prepared.
        //
        // Это состояние соответствует аварийному завершению
        // процесса посередине транзакции.

        fs::rename(&graph_path, &backup_path).unwrap();

        fs::write(
            &graph_path,
            r#"{"version":1,"graphs":[{"id":"interrupted"}]}"#,
        )
        .unwrap();

        fs::write(&temporary_path, "unfinished temporary content").unwrap();

        let journal = ProjectTransactionJournal {
            version: 1,

            phase: ProjectTransactionPhase::Prepared,

            entries: vec![ProjectTransactionEntry {
                target: "gamemodes/main.graph.json".into(),

                temporary: "gamemodes/.main.graph.recovery.txn".into(),

                backup: "gamemodes/.main.graph.recovery.bak".into(),

                had_destination: true,
            }],
        };

        write_transaction_journal(&root, &journal).unwrap();

        // Запускаем тот же Recovery, который выполняется при открытии.
        recover_generated_artifact_transaction(&root)
            .expect("Recovery должен восстановить прерванную транзакцию");

        assert_eq!(
            fs::read(&graph_path).unwrap(),
            original_graph_bytes,
            "Graph должен вернуться к исходному содержимому"
        );

        assert!(
            !backup_path.exists(),
            "Backup после успешного восстановления должен исчезнуть"
        );

        assert!(
            !temporary_path.exists(),
            "Временный файл после восстановления должен исчезнуть"
        );

        let validation = validate_generated_artifacts(&root, None, None).unwrap();

        assert_eq!(
            validation.status, "current",
            "Исходный Bundle должен снова проходить fingerprint validation"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finalizes_committed_transaction_without_rolling_back() {
        let root = prepare_generated_artifact_project();

        let generated_source = sample_generated_source();

        save_generated_artifact_bundle(&root, r#"{"version":1,"graphs":[]}"#, &generated_source)
            .unwrap();

        let graph_path = root.join("gamemodes/main.graph.json");

        let backup_path = root.join("gamemodes/.main.graph.committed.bak");

        let temporary_path = root.join("gamemodes/.main.graph.committed.txn");

        let committed_graph = br#"{"version":1,"graphs":[{"id":"committed"}]}"#;

        // Моделируем ситуацию:
        // commit marker уже записан, но приложение завершилось
        // до очистки backup и временных файлов.

        fs::copy(&graph_path, &backup_path).unwrap();

        fs::write(&graph_path, committed_graph).unwrap();

        fs::write(&temporary_path, "stale temporary file").unwrap();

        let journal = ProjectTransactionJournal {
            version: 1,

            phase: ProjectTransactionPhase::Committed,

            entries: vec![ProjectTransactionEntry {
                target: "gamemodes/main.graph.json".into(),

                temporary: "gamemodes/.main.graph.committed.txn".into(),

                backup: "gamemodes/.main.graph.committed.bak".into(),

                had_destination: true,
            }],
        };

        write_transaction_journal(&root, &journal).unwrap();

        recover_generated_artifact_transaction(&root)
            .expect("Recovery должен завершить очистку committed transaction");

        assert_eq!(
            fs::read(&graph_path).unwrap(),
            committed_graph,
            "Подтверждённая новая версия не должна откатываться"
        );

        assert!(!backup_path.exists(), "Старый backup должен быть удалён");

        assert!(
            !temporary_path.exists(),
            "Временный файл должен быть удалён"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn removes_orphaned_commit_marker_without_journal() {
        let root = prepare_generated_artifact_project();

        let marker_path = root.join(".samp_engine/generated-artifacts.transaction.commit");

        let journal_path = root.join(".samp_engine/generated-artifacts.transaction.json");

        // Создаём Commit Marker без Journal.
        //
        // Это состояние возникает, если приложение завершилось
        // после удаления Journal, но до удаления Marker.

        write_transaction_commit_marker(&root).expect("Commit Marker должен создаваться");

        assert!(marker_path.is_file());

        assert!(!journal_path.exists());

        recover_generated_artifact_transaction(&root)
            .expect("Recovery должен очистить Commit Marker без Journal");

        assert!(
            !marker_path.exists(),
            "Orphan Commit Marker должен быть удалён"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repairs_stale_compatibility_manifest_from_internal_copy() {
        let root = prepare_generated_artifact_project();

        let mut stale_manifest = sample_manifest();
        stale_manifest.name = "Stale Compatibility Copy".into();

        fs::write(
            root.join(PROJECT_FILE),
            serde_json::to_vec_pretty(&stale_manifest).unwrap(),
        )
        .unwrap();

        let opened = open_project(&root).expect("Проект должен открываться по Internal Manifest");

        assert_eq!(
            opened.manifest.name, "Manifest Test",
            "Internal Manifest должен оставаться главным источником"
        );

        let internal = fs::read(root.join(".samp_engine/project.json")).unwrap();
        let compatibility = fs::read(root.join(PROJECT_FILE)).unwrap();

        assert_eq!(
            internal, compatibility,
            "Обе копии Manifest должны быть синхронизированы"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migrates_root_only_legacy_manifest_into_internal_metadata() {
        let root = temp_project_root();

        fs::create_dir_all(root.join("gamemodes")).unwrap();

        let mut legacy = serde_json::to_value(sample_manifest()).unwrap();

        let object = legacy.as_object_mut().unwrap();

        object.remove("generated_script");
        object.remove("generated_source_map");
        object.remove("settings");

        fs::write(
            root.join(PROJECT_FILE),
            serde_json::to_vec_pretty(&legacy).unwrap(),
        )
        .unwrap();

        let opened = open_project(&root).expect("Старый root-only Manifest должен мигрировать");

        assert_eq!(
            opened.manifest.generated_script,
            "gamemodes/main.rust-generated.pwn"
        );

        assert_eq!(
            opened.manifest.generated_source_map,
            "gamemodes/main.rust-generated.source-map.json"
        );

        assert!(
            opened.manifest.settings.auto_save,
            "При отсутствии Settings должны использоваться стандартные настройки"
        );

        let internal_path = root.join(".samp_engine/project.json");

        assert!(
            internal_path.is_file(),
            "Internal Manifest должен быть создан автоматически"
        );

        let internal = fs::read(&internal_path).unwrap();
        let compatibility = fs::read(root.join(PROJECT_FILE)).unwrap();

        assert_eq!(
            internal, compatibility,
            "После миграции обе копии должны совпадать"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn falls_back_to_compatibility_manifest_when_internal_is_corrupted() {
        let root = prepare_generated_artifact_project();

        fs::write(
            root.join(".samp_engine/project.json"),
            b"{ invalid manifest",
        )
        .unwrap();

        let opened =
            open_project(&root).expect("Проект должен восстановиться из compatibility-копии");

        assert_eq!(opened.manifest.name, "Manifest Test");

        let internal = fs::read(root.join(".samp_engine/project.json")).unwrap();
        let compatibility = fs::read(root.join(PROJECT_FILE)).unwrap();

        assert_eq!(
            internal, compatibility,
            "Повреждённый Internal Manifest должен быть восстановлен"
        );

        let restored: ProjectManifest = serde_json::from_slice(&internal).unwrap();

        assert_eq!(restored.name, "Manifest Test");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rolls_back_manifest_pair_when_transaction_install_fails() {
        let root = prepare_generated_artifact_project();

        let internal_path = root.join(".samp_engine/project.json");
        let compatibility_path = root.join(PROJECT_FILE);

        let previous_internal = fs::read(&internal_path).unwrap();
        let previous_compatibility = fs::read(&compatibility_path).unwrap();

        let result = write_project_files_transactionally_with_hook(
            &root,
            vec![
                (
                    ".samp_engine/project.json".into(),
                    b"broken internal manifest".to_vec(),
                ),
                (
                    PROJECT_FILE.into(),
                    b"broken compatibility manifest".to_vec(),
                ),
            ],
            Some(1),
            || Ok(()),
        );

        assert!(
            result.is_err(),
            "Тестовая ошибка должна прервать транзакцию"
        );

        assert_eq!(
            fs::read(&internal_path).unwrap(),
            previous_internal,
            "Internal Manifest должен восстановиться"
        );

        assert_eq!(
            fs::read(&compatibility_path).unwrap(),
            previous_compatibility,
            "Compatibility Manifest должен восстановиться"
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migrates_legacy_project_without_manifests() {
        let root = temp_project_root();

        fs::create_dir_all(root.join(".samp_engine")).unwrap();
        fs::create_dir_all(root.join("gamemodes")).unwrap();
        fs::create_dir_all(root.join("pawno/include")).unwrap();

        let original_source = "// User-owned Pawn Source\nmain() {}\n";

        fs::write(
            root.join(".samp_engine/README.txt"),
            "Samp Engine project metadata.\n",
        )
        .unwrap();

        fs::write(root.join("gamemodes/main.pwn"), original_source).unwrap();

        assert!(!root.join(".samp_engine/project.json").exists());

        assert!(!root.join(PROJECT_FILE).exists());

        // Открытие должно распознать и мигрировать старый проект.
        let opened = open_project(&root).expect("Старый проект должен автоматически мигрировать");

        assert_eq!(opened.manifest.main_script, "gamemodes/main.pwn");

        assert_eq!(
            opened.manifest.generated_script,
            "gamemodes/main.rust-generated.pwn"
        );

        assert_eq!(
            opened.manifest.generated_source_map,
            "gamemodes/main.rust-generated.source-map.json"
        );

        assert!(
            opened.manifest.settings.auto_save,
            "Должны применяться стандартные настройки Autosave"
        );

        assert_eq!(
            opened.manifest.settings.include_paths,
            vec!["pawno/include", "include", "includes",]
        );

        // Пользовательский Pawn Source не должен измениться.
        assert_eq!(
            fs::read_to_string(root.join("gamemodes/main.pwn")).unwrap(),
            original_source
        );

        // Обе копии Manifest должны появиться.
        assert!(root.join(".samp_engine/project.json").is_file());

        assert!(root.join(PROJECT_FILE).is_file());

        // Если Graph отсутствовал, должен появиться стандартный.
        let graph_path = root.join("gamemodes/main.graph.json");

        assert!(
            graph_path.is_file(),
            "После миграции должен существовать Visual Graph"
        );

        let graph: serde_json::Value =
            serde_json::from_slice(&fs::read(&graph_path).unwrap()).unwrap();

        assert!(
            graph["eventGraph"]["nodes"].is_array(),
            "Default Graph должен содержать eventGraph.nodes"
        );

        // Копии Manifest идентичны.
        let internal = fs::read(root.join(".samp_engine/project.json")).unwrap();

        let compatibility = fs::read(root.join(PROJECT_FILE)).unwrap();

        assert_eq!(internal, compatibility);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn does_not_migrate_unmarked_pawn_directory() {
        let root = temp_project_root();

        fs::create_dir_all(root.join("gamemodes")).unwrap();

        fs::write(root.join("gamemodes/main.pwn"), "main() {}\n").unwrap();

        // Обычная папка с Pawn-файлом не должна автоматически
        // превращаться в проект Samp Engine.
        assert!(
            open_project(&root).is_err(),
            "Без служебного маркера миграция запрещена"
        );

        assert!(!root.join(".samp_engine/project.json").exists());

        assert!(!root.join(PROJECT_FILE).exists());

        fs::remove_dir_all(root).unwrap();
    }
}
