use crate::filesystem::canonical_directory;
use crate::gta_assets::{list_img_entries, parse_all_ide, IdeObject};

use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_SCAN_DEPTH: usize = 20;
const MAX_VISITED_ENTRIES: usize = 500_000;
const MAX_ASSETS: usize = 250_000;
const MAX_IMG_ARCHIVES: usize = 1_024;
const MAX_WARNINGS: usize = 32;
const MAX_SCAN_ROOTS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Model,
    TextureDictionary,
    Collision,
    Ipl,
    Ide,
    Image,
    PawnScript,
    Include,
    Audio,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AssetSource {
    File {
        relative_path: String,
    },
    Img {
        archive_path: String,
        entry_name: String,
        offset: u32,
        size: u32,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetEntry {
    pub id: String,
    pub source_id: usize,
    pub name: String,
    pub format: String,
    pub kind: AssetKind,

    pub source: AssetSource,

    pub size_bytes: Option<u64>,
    pub modified_unix_ms: Option<u64>,

    pub model_id: Option<i32>,
    pub txd_name: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetCatalogRoot {
    pub id: usize,
    pub label: String,
    pub path: String,
    pub asset_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetCatalog {
    pub root: String,
    pub roots: Vec<AssetCatalogRoot>,
    pub assets: Vec<AssetEntry>,

    pub scanned_files: usize,
    pub scanned_archives: usize,

    pub truncated: bool,
    pub warnings: Vec<String>,
}

struct ScanState<'a> {
    source_id: usize,
    max_assets: usize,
    assets: Vec<AssetEntry>,

    ide_by_model: &'a HashMap<String, IdeObject>,

    scanned_files: usize,
    scanned_archives: usize,
    visited_entries: usize,

    truncated: bool,
    warnings: Vec<String>,
    is_cancelled: &'a dyn Fn() -> bool,
    on_progress: &'a dyn Fn(usize, usize),
    cancelled: bool,
    progress_units: usize,
    last_progress_units: usize,
}

impl ScanState<'_> {
    /// Не отправляем событие на каждую запись — только пакетами.
    fn report_progress(&mut self, force: bool) {
        if force || self.progress_units.saturating_sub(self.last_progress_units) >= 512 {
            self.last_progress_units = self.progress_units;
            (self.on_progress)(self.progress_units, self.assets.len());
        }
    }

    fn warn(&mut self, message: String) {
        if self.warnings.len() < MAX_WARNINGS {
            self.warnings.push(message);
        }
    }
}

fn classify_extension(extension: &str) -> Option<AssetKind> {
    match extension {
        "dff" => Some(AssetKind::Model),
        "txd" => Some(AssetKind::TextureDictionary),
        "col" => Some(AssetKind::Collision),

        "ipl" => Some(AssetKind::Ipl),
        "ide" => Some(AssetKind::Ide),

        "bmp" | "png" | "jpg" | "jpeg" => Some(AssetKind::Image),

        "pwn" => Some(AssetKind::PawnScript),
        "inc" => Some(AssetKind::Include),

        "wav" | "mp3" | "ogg" | "flac" | "aac" | "m4a" | "wma" | "aif" | "aiff" | "voc" | "mp2" => {
            Some(AssetKind::Audio)
        }

        _ => None,
    }
}

fn modified_unix_ms(metadata: &fs::Metadata) -> Option<u64> {
    let duration = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;

    u64::try_from(duration.as_millis()).ok()
}

fn should_skip_directory(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".git" | "node_modules" | "target" | ".samp_engine" | ".samp_engine_cache"
    )
}

fn add_asset(
    state: &mut ScanState,
    name: &str,
    format: &str,
    kind: AssetKind,
    source: AssetSource,
    size_bytes: Option<u64>,
    modified: Option<u64>,
) {
    if state.assets.len() >= state.max_assets {
        state.truncated = true;
        return;
    }

    let local_id = match &source {
        AssetSource::File { relative_path } => {
            format!("file:{}", relative_path.to_ascii_lowercase())
        }
        AssetSource::Img {
            archive_path,
            entry_name,
            ..
        } => {
            format!(
                "img:{}:{}",
                archive_path.to_ascii_lowercase(),
                entry_name.to_ascii_lowercase()
            )
        }
    };

    let id = format!("{}:{}", state.source_id, local_id);

    let ide = if kind == AssetKind::Model {
        Path::new(name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| state.ide_by_model.get(&stem.to_ascii_lowercase()))
    } else {
        None
    };

    state.assets.push(AssetEntry {
        id,
        source_id: state.source_id,
        name: name.to_string(),
        format: format.to_string(),
        kind,
        source,
        size_bytes,
        modified_unix_ms: modified,

        model_id: ide.map(|item| item.id),
        txd_name: ide.map(|item| item.txd.clone()),
        category: ide.map(|item| item.category.clone()),
    });
}

fn index_img_archive(
    path: &Path,
    relative_path: &str,
    modified: Option<u64>,
    state: &mut ScanState,
) {
    if state.scanned_archives >= MAX_IMG_ARCHIVES {
        state.truncated = true;
        return;
    }

    state.scanned_archives += 1;

    let entries = match list_img_entries(path) {
        Ok(entries) => entries,
        Err(error) => {
            state.warn(format!("{}: {}", relative_path, error));
            return;
        }
    };

    for entry in entries {
        if (state.is_cancelled)() {
            state.cancelled = true;
            break;
        }

        state.progress_units = state.progress_units.saturating_add(1);
        state.report_progress(false);

        if state.assets.len() >= state.max_assets {
            state.truncated = true;
            break;
        }

        let extension = Path::new(&entry.name)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase);

        let Some(extension) = extension else {
            continue;
        };

        let Some(kind) = classify_extension(&extension) else {
            continue;
        };

        add_asset(
            state,
            &entry.name,
            &extension,
            kind,
            AssetSource::Img {
                archive_path: relative_path.to_string(),
                entry_name: entry.name.clone(),
                offset: entry.offset,
                size: entry.size,
            },
            None,
            modified,
        );
    }
}

fn scan_directory(
    root: &Path,
    directory: &Path,
    depth: usize,
    state: &mut ScanState<'_>,
) -> Result<(), String> {
    if (state.is_cancelled)() {
        state.cancelled = true;
        return Ok(());
    }

    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if directory != root => {
            state.warn(format!(
                "Не удалось прочитать {}: {}",
                directory.display(),
                error
            ));
            return Ok(());
        }
        Err(error) => {
            return Err(format!("Не удалось открыть корень ресурсов: {error}"));
        }
    };

    for entry in entries {
        if (state.is_cancelled)() {
            state.cancelled = true;
            break;
        }

        if state.visited_entries >= MAX_VISITED_ENTRIES {
            state.truncated = true;
            break;
        }

        if state.truncated {
            break;
        }

        state.visited_entries += 1;
        state.progress_units = state.progress_units.saturating_add(1);
        state.report_progress(false);

        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                state.warn(format!("Ошибка чтения записи каталога: {error}"));
                continue;
            }
        };

        let path = entry.path();

        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                state.warn(format!("Не удалось проверить запись: {error}"));
                continue;
            }
        };

        // Запрещаем переход через символические ссылки.
        if metadata.file_type().is_symlink() {
            continue;
        }

        if metadata.is_dir() {
            let directory_name = entry.file_name();

            if directory_name.to_str().is_some_and(should_skip_directory) {
                continue;
            }

            if depth >= MAX_SCAN_DEPTH {
                state.truncated = true;
                break;
            }

            let canonical = match path.canonicalize() {
                Ok(path) => path,
                Err(_) => continue,
            };

            if !canonical.starts_with(root) {
                continue;
            }

            scan_directory(root, &canonical, depth + 1, state)?;

            if state.cancelled {
                break;
            }

            continue;
        }

        if !metadata.is_file() {
            continue;
        }

        state.scanned_files += 1;

        let relative = match path.strip_prefix(root) {
            Ok(relative) => relative,
            Err(_) => continue,
        };

        let Some(relative_path) = relative.to_str() else {
            state.warn("Пропущен ресурс с неподдерживаемым именем пути".into());
            continue;
        };

        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase);

        let Some(extension) = extension else {
            continue;
        };

        if extension == "img" {
            index_img_archive(&path, relative_path, modified_unix_ms(&metadata), state);

            if state.cancelled {
                break;
            }

            continue;
        }

        let Some(kind) = classify_extension(&extension) else {
            continue;
        };

        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };

        add_asset(
            state,
            name,
            &extension,
            kind,
            AssetSource::File {
                relative_path: relative_path.to_string(),
            },
            Some(metadata.len()),
            modified_unix_ms(&metadata),
        );
    }

    Ok(())
}

/// Строит каталог ресурсов выбранной установки GTA SA.
fn scan_gta_assets_single<F, P>(
    root: &Path,
    label: &str,
    source_id: usize,
    max_assets: usize,
    is_cancelled: &F,
    on_progress: &P,
) -> Result<AssetCatalog, String>
where
    F: Fn() -> bool,
    P: Fn(usize, usize),
{
    if is_cancelled() {
        return Err("Сканирование Asset Browser отменено".to_string());
    }

    let root = canonical_directory(root)?;
    let root_string = root.to_string_lossy().into_owned();

    let mut ide_by_model = HashMap::new();

    for object in parse_all_ide(&root) {
        if is_cancelled() {
            return Err("Сканирование Asset Browser отменено".to_string());
        }
        ide_by_model
            .entry(object.model.to_ascii_lowercase())
            .or_insert(object);
    }

    let mut state = ScanState {
        assets: Vec::new(),
        ide_by_model: &ide_by_model,

        source_id,
        max_assets,

        scanned_files: 0,
        scanned_archives: 0,
        visited_entries: 0,

        truncated: false,
        warnings: Vec::new(),
        is_cancelled,
        on_progress,
        cancelled: false,
        progress_units: 0,
        last_progress_units: 0,
    };

    scan_directory(&root, &root, 0, &mut state)?;
    state.report_progress(true);

    if state.cancelled || is_cancelled() {
        return Err("Сканирование Asset Browser отменено".to_string());
    }

    state.assets.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });

    let asset_count = state.assets.len();

    Ok(AssetCatalog {
        root: root_string.clone(),
        roots: vec![AssetCatalogRoot {
            id: source_id,
            label: label.to_string(),
            path: root_string,
            asset_count,
        }],
        assets: state.assets,
        scanned_files: state.scanned_files,
        scanned_archives: state.scanned_archives,
        truncated: state.truncated,
        warnings: state.warnings,
    })
}

/// Индексирует GTA SA и дополнительные источники ресурсов.
pub fn scan_gta_assets_with_sources(
    root: &Path,
    additional_roots: Vec<(PathBuf, String)>,
) -> Result<AssetCatalog, String> {
    scan_gta_assets_with_sources_and_cancel(root, additional_roots, || false)
}

/// Индексирует все источники с кооперативной отменой между директориями,
/// файлами и записями IMG-архивов.
pub fn scan_gta_assets_with_sources_and_cancel<F>(
    root: &Path,
    additional_roots: Vec<(PathBuf, String)>,
    is_cancelled: F,
) -> Result<AssetCatalog, String>
where
    F: Fn() -> bool,
{
    scan_gta_assets_with_callbacks_and_cancel(root, additional_roots, is_cancelled, |_, _| {})
}

/// Строит отпечаток каталогов для быстрого повторного открытия Asset Browser.
/// Учитываются пути, размеры и время изменения файлов; символические ссылки пропускаются.
fn catalog_sources_fingerprint(root: &Path, additional_roots: &[(PathBuf, String)]) -> String {
    let mut roots = Vec::with_capacity(additional_roots.len() + 1);
    roots.push((root.to_path_buf(), "GTA SA".to_string()));
    roots.extend(additional_roots.iter().cloned());

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    "asset-catalog-v2".hash(&mut hasher);

    for (path, label) in roots {
        label.hash(&mut hasher);
        path.to_string_lossy().to_ascii_lowercase().hash(&mut hasher);

        let Ok(canonical) = canonical_directory(&path) else {
            "missing-or-invalid".hash(&mut hasher);
            continue;
        };

        // Сортировка делает ключ стабильным независимо от порядка read_dir.
        let mut records = Vec::<(String, u64, u64)>::new();
        let mut pending = vec![canonical.clone()];
        let mut visited = 0usize;

        while let Some(directory) = pending.pop() {
            if visited >= MAX_VISITED_ENTRIES {
                "fingerprint-truncated".hash(&mut hasher);
                break;
            }

            let Ok(entries) = fs::read_dir(&directory) else { continue; };
            for entry in entries.flatten() {
                visited = visited.saturating_add(1);
                if visited >= MAX_VISITED_ENTRIES { break; }

                let path = entry.path();
                let Ok(metadata) = fs::symlink_metadata(&path) else { continue; };
                if metadata.file_type().is_symlink() { continue; }

                if metadata.is_dir() {
                    let name = entry.file_name();
                    if name.to_str().is_some_and(should_skip_directory) { continue; }
                    pending.push(path.clone());
                } else if metadata.is_file() {
                    let Ok(relative) = path.strip_prefix(&canonical) else { continue; };
                    records.push((
                        relative.to_string_lossy().to_ascii_lowercase(),
                        metadata.len(),
                        modified_unix_ms(&metadata).unwrap_or_default(),
                    ));
                }
            }
        }

        records.sort();
        records.hash(&mut hasher);
    }

    format!("{:016x}", hasher.finish())
}

/// Индексирует все источники с кооперативной отменой и пакетным progress callback.
pub fn scan_gta_assets_with_callbacks_and_cancel<F, P>(
    root: &Path,
    additional_roots: Vec<(PathBuf, String)>,
    is_cancelled: F,
    on_progress: P,
) -> Result<AssetCatalog, String>
where
    F: Fn() -> bool,
    P: Fn(usize, usize),
{
    if is_cancelled() {
        return Err("Сканирование Asset Browser отменено".to_string());
    }

    // Кеш каталога ускоряет повторное открытие; изменение файлов инвалидирует запись.
    const CATALOG_CACHE_LIMIT: u64 = 128 * 1024 * 1024;
    let cache_key = format!("asset-browser-catalog-v2:{}", catalog_sources_fingerprint(root, &additional_roots));

    if let Some(bytes) = crate::asset_cache::read_disk_cache("catalog", &cache_key, CATALOG_CACHE_LIMIT) {
        use bincode::Options;
        if let Ok(catalog) = bincode::DefaultOptions::new()
            .with_limit(CATALOG_CACHE_LIMIT)
            .deserialize::<AssetCatalog>(&bytes)
        {
            if !is_cancelled() {
                on_progress(1, catalog.assets.len());
                return Ok(catalog);
            }
            return Err("Сканирование Asset Browser отменено".to_string());
        }
    }

    let primary_root = canonical_directory(root)?;

    let mut candidates = vec![(primary_root.clone(), "GTA SA".to_string())];

    let mut seen_roots = HashSet::new();
    seen_roots.insert(primary_root.to_string_lossy().to_ascii_lowercase());

    let mut initial_warnings = Vec::new();

    for (path, label) in additional_roots {
        if is_cancelled() {
            return Err("Сканирование Asset Browser отменено".to_string());
        }

        match canonical_directory(&path) {
            Ok(canonical) => {
                let key = canonical.to_string_lossy().to_ascii_lowercase();

                if !seen_roots.insert(key) {
                    continue;
                }

                if candidates.len() >= MAX_SCAN_ROOTS {
                    return Err(format!(
                        "Превышено максимальное количество источников: {MAX_SCAN_ROOTS}"
                    ));
                }

                candidates.push((canonical, label));
            }
            Err(error) => {
                if initial_warnings.len() < MAX_WARNINGS {
                    initial_warnings.push(format!("Источник «{label}» пропущен: {error}"));
                }
            }
        }
    }

    let mut combined = AssetCatalog {
        root: primary_root.to_string_lossy().into_owned(),
        roots: Vec::new(),
        assets: Vec::new(),
        scanned_files: 0,
        scanned_archives: 0,
        truncated: false,
        warnings: initial_warnings,
    };

    for (source_id, (source_root, label)) in candidates.into_iter().enumerate() {
        if is_cancelled() {
            return Err("Сканирование Asset Browser отменено".to_string());
        }

        let remaining_assets = MAX_ASSETS.saturating_sub(combined.assets.len());

        if remaining_assets == 0 {
            combined.truncated = true;
            break;
        }

        let scanned = match scan_gta_assets_single(
            &source_root,
            &label,
            source_id,
            remaining_assets,
            &is_cancelled,
            &on_progress,
        ) {
            Ok(catalog) => catalog,
            Err(error) if is_cancelled() => return Err(error),
            Err(error) if source_id > 0 => {
                if combined.warnings.len() < MAX_WARNINGS {
                    combined.warnings.push(format!(
                        "Источник «{label}» не удалось просканировать: {error}"
                    ));
                }

                continue;
            }
            Err(error) => return Err(error),
        };

        combined.roots.extend(scanned.roots);
        combined.assets.extend(scanned.assets);

        combined.scanned_files += scanned.scanned_files;
        combined.scanned_archives += scanned.scanned_archives;

        combined.truncated |= scanned.truncated;

        for warning in scanned.warnings {
            if combined.warnings.len() >= MAX_WARNINGS {
                break;
            }

            combined.warnings.push(format!("{label}: {warning}"));
        }
    }

    combined.assets.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.source_id.cmp(&b.source_id))
            .then_with(|| a.id.cmp(&b.id))
    });

    // Ошибка сериализации/записи кеша не должна ломать работу Asset Browser.
    use bincode::Options;
    if let Ok(bytes) = bincode::DefaultOptions::new()
        .with_limit(CATALOG_CACHE_LIMIT)
        .serialize(&combined)
    {
        crate::asset_cache::write_disk_cache("catalog", &cache_key, &bytes, CATALOG_CACHE_LIMIT as usize);
    }

    Ok(combined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn asset_scan_can_be_cancelled_before_directory_traversal() {
        let root = temp_root();
        fs::create_dir_all(&root).expect("Временная директория должна создаваться");

        let result = scan_gta_assets_with_sources_and_cancel(&root, Vec::new(), || true);

        assert!(result
            .expect_err("Отменённое сканирование не должно возвращать каталог")
            .contains("отменено"));

        fs::remove_dir_all(root).expect("Временная директория должна удаляться");
    }

    fn temp_root() -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();

        let root = std::env::temp_dir().join(format!(
            "samp_engine_asset_browser_{}_{}",
            std::process::id(),
            timestamp
        ));

        fs::create_dir_all(&root).unwrap();

        root
    }

    #[test]
    fn indexes_loose_assets_and_ide_metadata() {
        let root = temp_root();

        fs::create_dir_all(root.join("models")).unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("audio")).unwrap();

        fs::write(root.join("models/bank.dff"), b"dff").unwrap();
        fs::write(root.join("models/bank.txd"), b"txd").unwrap();
        fs::write(root.join("models/preview.png"), b"png").unwrap();

        fs::write(
            root.join("data/default.ide"),
            "objs\n100, bank, bank_txd\nend\n",
        )
        .unwrap();

        fs::write(root.join("main.pwn"), "main() {}").unwrap();
        fs::write(root.join("main.inc"), "// include").unwrap();
        fs::write(root.join("audio/engine.wav"), b"audio").unwrap();

        fs::write(root.join("ignored.txt"), b"ignored").unwrap();

        let catalog = scan_gta_assets_with_sources(&root, Vec::new()).unwrap();

        let dff = catalog
            .assets
            .iter()
            .find(|asset| asset.format == "dff")
            .unwrap();

        assert_eq!(dff.model_id, Some(100));
        assert_eq!(dff.txd_name.as_deref(), Some("bank_txd"));
        assert_eq!(dff.category.as_deref(), Some("object"));

        assert!(catalog.assets.iter().any(|a| a.format == "txd"));
        assert!(catalog.assets.iter().any(|a| a.format == "png"));
        assert!(catalog.assets.iter().any(|a| a.format == "ide"));
        assert!(catalog.assets.iter().any(|a| a.format == "pwn"));
        assert!(catalog.assets.iter().any(|a| a.format == "inc"));
        assert!(catalog.assets.iter().any(|a| a.format == "wav"));

        assert!(!catalog.assets.iter().any(|a| { a.name == "ignored.txt" }));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn indexes_assets_inside_img_archives() {
        let root = temp_root();
        let models = root.join("models");

        fs::create_dir_all(&models).unwrap();

        let archive = models.join("gta3.img");

        let mut data = b"VER2".to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());

        let mut record = [0u8; 32];

        record[0..4].copy_from_slice(&1u32.to_le_bytes());
        record[4..8].copy_from_slice(&1u32.to_le_bytes());
        record[8..16].copy_from_slice(b"arch.dff");

        data.extend_from_slice(&record);
        data.resize(4096, 0);

        fs::write(&archive, data).unwrap();

        let catalog = scan_gta_assets_with_sources(&root, Vec::new()).unwrap();

        let model = catalog
            .assets
            .iter()
            .find(|asset| asset.name == "arch.dff")
            .unwrap();

        assert_eq!(model.format, "dff");
        assert!(matches!(&model.source, AssetSource::Img { .. }));

        assert_eq!(catalog.scanned_archives, 1);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn indexes_resources_from_multiple_sources() {
        let gta_root = temp_root();
        let project_root = temp_root();
        let bundled_root = temp_root();

        fs::create_dir_all(gta_root.join("models")).unwrap();
        fs::write(gta_root.join("models/test.dff"), b"dff").unwrap();

        fs::create_dir_all(project_root.join("scripts")).unwrap();
        fs::create_dir_all(project_root.join("audio")).unwrap();

        fs::write(project_root.join("scripts/gamemode.pwn"), "main() {}").unwrap();
        fs::write(project_root.join("shared.inc"), "// project include").unwrap();
        fs::write(project_root.join("audio/music.ogg"), b"audio").unwrap();

        fs::create_dir_all(bundled_root.join("pawno/include")).unwrap();

        fs::write(bundled_root.join("pawno/new.pwn"), "main() {}").unwrap();
        fs::write(bundled_root.join("pawno/include/a_samp.inc"), "// bundled").unwrap();
        fs::write(bundled_root.join("shared.inc"), "// bundled include").unwrap();

        let catalog = scan_gta_assets_with_sources(
            &gta_root,
            vec![
                (project_root.clone(), "Проект".to_string()),
                (bundled_root.clone(), "Samp Engine".to_string()),
            ],
        )
        .unwrap();

        assert_eq!(catalog.roots.len(), 3);

        assert_eq!(catalog.roots[0].label, "GTA SA");
        assert_eq!(catalog.roots[1].label, "Проект");
        assert_eq!(catalog.roots[2].label, "Samp Engine");

        let gamemode = catalog
            .assets
            .iter()
            .find(|asset| asset.name == "gamemode.pwn")
            .unwrap();

        assert_eq!(gamemode.kind, AssetKind::PawnScript);
        assert_eq!(gamemode.source_id, 1);

        let bundled_pawn = catalog
            .assets
            .iter()
            .find(|asset| asset.name == "new.pwn")
            .unwrap();

        assert_eq!(bundled_pawn.kind, AssetKind::PawnScript);
        assert_eq!(bundled_pawn.source_id, 2);

        assert!(catalog
            .assets
            .iter()
            .any(|asset| { asset.name == "a_samp.inc" && asset.kind == AssetKind::Include }));

        assert!(catalog
            .assets
            .iter()
            .any(|asset| { asset.name == "music.ogg" && asset.kind == AssetKind::Audio }));

        let shared_ids: Vec<&str> = catalog
            .assets
            .iter()
            .filter(|asset| asset.name == "shared.inc")
            .map(|asset| asset.id.as_str())
            .collect();

        assert_eq!(shared_ids.len(), 2);
        assert_ne!(shared_ids[0], shared_ids[1]);

        fs::remove_dir_all(gta_root).unwrap();
        fs::remove_dir_all(project_root).unwrap();
        fs::remove_dir_all(bundled_root).unwrap();
    }

    #[test]
    fn rejects_file_as_asset_root() {
        let root = temp_root();
        let file = root.join("not_a_directory");

        fs::write(&file, b"test").unwrap();

        assert!(scan_gta_assets_with_sources(&file, Vec::new()).is_err());

        fs::remove_dir_all(root).unwrap();
    }
}
