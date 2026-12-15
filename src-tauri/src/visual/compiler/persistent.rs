//! Версионированный формат дискового кэша Rust Visual Compiler.
//!
//! Payload отделён от внутренних Rust-структур. Совместимость задаётся явными
//! версиями generator/IR/SourceMap, а повреждение обнаруживается checksum.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PERSISTENT_CACHE_FORMAT_VERSION: u32 = 1;
pub const PERSISTENT_CACHE_GENERATOR_VERSION: u32 = 2;
pub const PERSISTENT_CACHE_SOURCE_MAP_VERSION: u32 = 2;
pub const PERSISTENT_CACHE_IR_SCHEMA_VERSION: u32 = 1;
const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 512;
const MAX_TOTAL_CACHE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_CACHE_KEY_LENGTH: usize = 128;
const MAX_UNIT_ID_BYTES: usize = 1024;
const MAX_FINGERPRINT_BYTES: usize = 256;
const ORPHAN_TEMP_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistentCacheEnvelope {
    pub format_version: u32,
    pub generator_version: u32,
    pub source_map_version: u32,
    pub ir_schema_version: u32,
    pub cache_key: String,
    pub payload_checksum: String,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistentCacheEntryMetadata {
    pub unit_id: String,
    pub fingerprint: String,
    pub payload_bytes: u64,
    pub checksum: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistentCacheManifest {
    pub format_version: u32,
    pub generator_version: u32,
    pub source_map_version: u32,
    pub ir_schema_version: u32,
    pub fingerprint_version: u32,
    pub entries: std::collections::BTreeMap<String, PersistentCacheEntryMetadata>,
}

impl Default for PersistentCacheManifest {
    fn default() -> Self {
        Self {
            format_version: PERSISTENT_CACHE_FORMAT_VERSION,
            generator_version: PERSISTENT_CACHE_GENERATOR_VERSION,
            source_map_version: PERSISTENT_CACHE_SOURCE_MAP_VERSION,
            ir_schema_version: PERSISTENT_CACHE_IR_SCHEMA_VERSION,
            fingerprint_version: super::incremental::GRAPH_FINGERPRINT_VERSION,
            entries: std::collections::BTreeMap::new(),
        }
    }
}

impl PersistentCacheManifest {
    pub fn is_compatible(&self) -> bool {
        if self.format_version != PERSISTENT_CACHE_FORMAT_VERSION
            || self.generator_version != PERSISTENT_CACHE_GENERATOR_VERSION
            || self.source_map_version != PERSISTENT_CACHE_SOURCE_MAP_VERSION
            || self.ir_schema_version != PERSISTENT_CACHE_IR_SCHEMA_VERSION
            || self.fingerprint_version != super::incremental::GRAPH_FINGERPRINT_VERSION
            || self.entries.len() > MAX_CACHE_ENTRIES
        {
            return false;
        }

        // Ограничиваем и количество записей, и суммарный объём заявленных payloads.
        let mut total_payload_bytes = 0u64;
        self.entries.iter().all(|(key, metadata)| {
            total_payload_bytes = total_payload_bytes.saturating_add(metadata.payload_bytes);

            validate_cache_key(key).is_ok()
                && key == &unit_entry_key(&metadata.unit_id, &metadata.fingerprint)
                && !metadata.unit_id.is_empty()
                && metadata.unit_id.len() <= MAX_UNIT_ID_BYTES
                && !metadata.fingerprint.is_empty()
                && metadata.fingerprint.len() <= MAX_FINGERPRINT_BYTES
                && metadata.payload_bytes > 0
                && metadata.payload_bytes <= MAX_ENTRY_BYTES
                && is_valid_checksum(&metadata.checksum)
        }) && total_payload_bytes <= MAX_TOTAL_CACHE_BYTES
    }
}

/// Сериализуемая единица Rust Pawn Backend для межсессионного кэша.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistentUnitCachePayload {
    pub unit_id: String,
    pub fingerprint: String,
    pub generated: crate::visual::compiler::backend::PawnGeneratedSource,
}

pub fn validate_cache_key(cache_key: &str) -> Result<()> {
    if cache_key.is_empty()
        || cache_key.len() > MAX_CACHE_KEY_LENGTH
        || !cache_key.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
        })
        || cache_key == "."
        || cache_key == ".."
        || cache_key.ends_with(".json")
    {
        return Err(anyhow!("Недопустимый persistent cache key"));
    }
    Ok(())
}

pub fn encode_entry<T: Serialize>(cache_key: &str, payload: &T) -> Result<Vec<u8>> {
    validate_cache_key(cache_key)?;
    let payload = serde_json::to_value(payload).context("Сериализация cache payload")?;
    let payload_bytes = serde_json::to_vec(&payload).context("Кодирование cache payload")?;
    let envelope = PersistentCacheEnvelope {
        format_version: PERSISTENT_CACHE_FORMAT_VERSION,
        generator_version: PERSISTENT_CACHE_GENERATOR_VERSION,
        source_map_version: PERSISTENT_CACHE_SOURCE_MAP_VERSION,
        ir_schema_version: PERSISTENT_CACHE_IR_SCHEMA_VERSION,
        cache_key: cache_key.to_string(),
        payload_checksum: checksum(&payload_bytes),
        payload,
    };
    let bytes = serde_json::to_vec(&envelope).context("Сериализация cache envelope")?;
    if bytes.len() as u64 > entry_size_limit(cache_key) {
        return Err(anyhow!("Persistent cache entry превышает лимит размера"));
    }
    Ok(bytes)
}

pub fn decode_entry<T: DeserializeOwned>(cache_key: &str, bytes: &[u8]) -> Result<T> {
    validate_cache_key(cache_key)?;
    if bytes.len() as u64 > entry_size_limit(cache_key) {
        return Err(anyhow!("Persistent cache entry превышает лимит размера"));
    }
    let envelope: PersistentCacheEnvelope =
        serde_json::from_slice(bytes).context("Повреждённый cache envelope")?;
    if envelope.format_version != PERSISTENT_CACHE_FORMAT_VERSION
        || envelope.generator_version != PERSISTENT_CACHE_GENERATOR_VERSION
        || envelope.source_map_version != PERSISTENT_CACHE_SOURCE_MAP_VERSION
        || envelope.ir_schema_version != PERSISTENT_CACHE_IR_SCHEMA_VERSION
    {
        return Err(anyhow!("Версия persistent cache entry несовместима"));
    }
    if envelope.cache_key != cache_key {
        return Err(anyhow!("Persistent cache key не совпадает с envelope"));
    }
    let payload_bytes =
        serde_json::to_vec(&envelope.payload).context("Проверка cache payload")?;
    if checksum(&payload_bytes) != envelope.payload_checksum {
        return Err(anyhow!("Checksum persistent cache entry не совпадает"));
    }
    serde_json::from_value(envelope.payload).context("Десериализация cache payload")
}

/// Отсутствующая или повреждённая запись безопасно превращается в cache miss.
///
/// Размер повторно проверяется после открытия и непосредственно во время чтения.
/// Сверка file identity обнаруживает подмену проверенного файла symlink-ом.
fn read_entry_with_decode_policy<T: DeserializeOwned>(
    directory: &Path,
    cache_key: &str,
    strict_decode: bool,
) -> Result<Option<T>> {
    validate_cache_key(cache_key)?;

    let directory_metadata = match fs::symlink_metadata(directory) {
        Ok(metadata) if metadata.file_type().is_dir() => metadata,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Проверка persistent cache directory"),
    };
    let _ = directory_metadata;

    let path = entry_path(directory, cache_key);
    let path_metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => metadata,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("Проверка {}", path.display())),
    };

    let size_limit = entry_size_limit(cache_key);
    if path_metadata.len() > size_limit {
        return Ok(None);
    }

    let file = match OpenOptions::new().read(true).open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("Чтение {}", path.display())),
    };
    let opened_metadata = file.metadata().context("Получение метаданных cache entry")?;
    if !opened_metadata.file_type().is_file()
        || opened_metadata.len() > size_limit
        || !same_file_identity(&path_metadata, &opened_metadata)
    {
        return Ok(None);
    }

    let mut bytes = Vec::with_capacity(opened_metadata.len().min(size_limit) as usize);
    let mut bounded_reader = file.take(size_limit.saturating_add(1));
    bounded_reader.read_to_end(&mut bytes).context("Чтение cache entry")?;
    if bytes.len() as u64 > size_limit {
        return Ok(None);
    }

    match decode_entry(cache_key, &bytes) {
        Ok(value) => Ok(Some(value)),
        Err(error) if strict_decode => Err(error)
            .with_context(|| format!("Повреждённая persistent cache entry '{cache_key}'")),
        Err(_) => Ok(None),
    }
}

pub fn read_entry<T: DeserializeOwned>(directory: &Path, cache_key: &str) -> Result<Option<T>> {
    read_entry_with_decode_policy(directory, cache_key, false)
}

/// Читает manifest: отсутствие/несовместимая схема дают cache miss,
/// повреждённый или подменённый файл возвращает ошибку для Recovery Diagnostics.
pub fn read_manifest(directory: &Path) -> Result<Option<PersistentCacheManifest>> {
    match fs::symlink_metadata(directory) {
        Ok(metadata) if metadata.file_type().is_dir() => {}
        Ok(_) => return Err(anyhow!("Persistent cache directory не является обычной директорией")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Проверка persistent cache directory"),
    }

    let path = entry_path(directory, "manifest");
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => {
            if metadata.len() > MAX_MANIFEST_BYTES {
                return Err(anyhow!("Persistent cache manifest превышает лимит размера"));
            }
        }
        Ok(_) => return Err(anyhow!("Persistent cache manifest не является обычным файлом")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Проверка persistent cache manifest"),
    }

    let manifest = read_entry_with_decode_policy::<PersistentCacheManifest>(
        directory,
        "manifest",
        true,
    )?;

    // Старый fingerprint contract — штатный cache miss; некорректный envelope уже
    // вернул ошибку выше и будет показан пользователю как восстановление кэша.
    Ok(manifest.filter(PersistentCacheManifest::is_compatible))
}

/// Сохраняет только manifest текущего формата.
pub fn write_manifest(directory: &Path, manifest: &PersistentCacheManifest) -> Result<PathBuf> {
    if !manifest.is_compatible() {
        return Err(anyhow!("Нельзя сохранять несовместимый persistent cache manifest"));
    }
    write_entry(directory, "manifest", manifest)
}

/// Готовит изолированный кэш внутри служебного каталога проекта.
pub fn prepare_project_cache_directory(project_root: &Path) -> Result<PathBuf> {
    let root = project_root.canonicalize().context("Канонизация root проекта для compiler cache")?;
    if !root.is_dir() {
        return Err(anyhow!("Root проекта для compiler cache не является директорией"));
    }

    let engine_dir = root.join(".samp_engine");
    ensure_real_directory(&engine_dir, "служебного каталога проекта")?;
    let canonical_engine_dir = engine_dir.canonicalize().context("Канонизация .samp_engine")?;
    if !canonical_engine_dir.starts_with(&root) {
        return Err(anyhow!("Compiler cache directory выходит за пределы проекта"));
    }

    let cache_dir = canonical_engine_dir.join("compiler-cache");
    ensure_real_directory(&cache_dir, "каталога compiler cache")?;
    let canonical_cache_dir = cache_dir.canonicalize().context("Канонизация compiler cache")?;
    if !canonical_cache_dir.starts_with(&canonical_engine_dir) {
        return Err(anyhow!("Compiler cache directory содержит небезопасный путь"));
    }
    Ok(canonical_cache_dir)
}

fn ensure_real_directory(path: &Path, description: &str) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => Ok(()),
        Ok(_) => Err(anyhow!("{description} не должен быть symlink или special file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(path) {
                Ok(()) => {}
                Err(create_error) if create_error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(create_error) => {
                    return Err(create_error).with_context(|| format!("Создание {description}"));
                }
            }
            let metadata = fs::symlink_metadata(path).context("Повторная проверка каталога")?;
            if !metadata.file_type().is_dir() {
                return Err(anyhow!("{description} был подменён во время создания"));
            }
            Ok(())
        }
        Err(error) => Err(error).with_context(|| format!("Проверка {description}")),
    }
}

/// Стабильный ключ entry, не содержащий пользовательские ID и разделители путей.
pub fn unit_entry_key(unit_id: &str, fingerprint: &str) -> String {
    let input = format!("{unit_id}\0{fingerprint}");
    format!("unit-{:016x}", fnv1a64(input.as_bytes()))
}

/// Загружает unit только если manifest, envelope и compilation identity совпадают.
pub fn read_unit_entry(
    directory: &Path,
    manifest: &PersistentCacheManifest,
    unit_id: &str,
    fingerprint: &str,
) -> Result<Option<crate::visual::compiler::backend::PawnGeneratedSource>> {
    let key = unit_entry_key(unit_id, fingerprint);
    let Some(metadata) = manifest.entries.get(&key) else {
        return Ok(None);
    };
    if metadata.unit_id != unit_id || metadata.fingerprint != fingerprint {
        return Err(anyhow!(
            "Persistent cache manifest содержит чужую identity для unit '{unit_id}'"
        ));
    }

    // Если entry физически существует, но не проходит декодирование,
    // ошибку нужно показать в Recovery Diagnostics, а не скрывать как cache miss.
    let Some(payload) =
        read_entry_with_decode_policy::<PersistentUnitCachePayload>(directory, &key, true)?
    else {
        return Ok(None);
    };

    if payload.unit_id != unit_id || payload.fingerprint != fingerprint {
        return Err(anyhow!(
            "Persistent cache payload содержит чужую identity для unit '{unit_id}'"
        ));
    }

    let payload_bytes = serde_json::to_vec(&payload).context("Размер persistent unit payload")?;
    if metadata.payload_bytes != payload_bytes.len() as u64
        || metadata.checksum != checksum(&payload_bytes)
    {
        return Err(anyhow!(
            "Persistent cache payload checksum/size не совпадает для unit '{unit_id}'"
        ));
    }
    Ok(Some(payload.generated))
}

/// Записывает unit и обновляет in-memory manifest; manifest публикуется отдельно batch-ом.
pub fn stage_unit_entry(
    directory: &Path,
    manifest: &mut PersistentCacheManifest,
    unit_id: &str,
    fingerprint: &str,
    generated: &crate::visual::compiler::backend::PawnGeneratedSource,
) -> Result<()> {
    let key = unit_entry_key(unit_id, fingerprint);
    let payload = PersistentUnitCachePayload {
        unit_id: unit_id.to_string(),
        fingerprint: fingerprint.to_string(),
        generated: generated.clone(),
    };
    let payload_bytes = serde_json::to_vec(&payload).context("Сериализация persistent unit metadata")?;
    write_entry(directory, &key, &payload)?;

    manifest.entries.insert(key, PersistentCacheEntryMetadata {
        unit_id: unit_id.to_string(),
        fingerprint: fingerprint.to_string(),
        payload_bytes: payload_bytes.len() as u64,
        checksum: checksum(&payload_bytes),
    });
    Ok(())
}

/// Удаляет устаревшие entries и соблюдает общий лимит дискового кэша.
pub fn prune_cache_entries(
    directory: &Path,
    manifest: &mut PersistentCacheManifest,
    retained_keys: &std::collections::BTreeSet<String>,
) -> Result<usize> {
    let mut removed = 0usize;
    let mut total_bytes = manifest.entries.values()
        .map(|entry| entry.payload_bytes)
        .fold(0u64, u64::saturating_add);

    let mut candidates = manifest.entries.keys()
        .filter(|key| !retained_keys.contains(*key))
        .cloned()
        .collect::<Vec<_>>();
    candidates.extend(manifest.entries.keys()
        .filter(|key| retained_keys.contains(*key))
        .cloned());

    for key in candidates {
        validate_cache_key(&key).context("Недопустимый ключ в persistent cache manifest")?;
        if manifest.entries.len() <= MAX_CACHE_ENTRIES
            && total_bytes <= MAX_TOTAL_CACHE_BYTES
        {
            break;
        }
        let Some(metadata) = manifest.entries.remove(&key) else { continue; };
        total_bytes = total_bytes.saturating_sub(metadata.payload_bytes);
        let path = entry_path(directory, &key);
        match fs::symlink_metadata(&path) {
            Ok(file) if file.file_type().is_file() => {
                fs::remove_file(&path).with_context(|| format!("Удаление устаревшего cache entry {}", path.display()))?;
                removed = removed.saturating_add(1);
            }
            Ok(_) => return Err(anyhow!("Cache entry path не должен быть symlink или special file")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Проверка устаревшего cache entry"),
        }
    }

    // Orphan unit entry может быть опубликован другим процессом до его manifest batch.
    // Удаляем только записи старше того же безопасного окна, что и temp-файлы.
    let directory_entries = fs::read_dir(directory).context("Чтение persistent cache directory")?;
    let now = SystemTime::now();
    for entry in directory_entries {
        let entry = entry.context("Чтение cache directory entry")?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue; };
        let Some(key) = name.strip_suffix(".json") else { continue; };

        if !key.starts_with("unit-")
            || manifest.entries.contains_key(key)
            || validate_cache_key(key).is_err()
        {
            continue;
        }

        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => metadata,
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).context("Проверка orphan persistent unit entry"),
        };
        let modified = match metadata.modified() {
            Ok(modified) => modified,
            Err(_) => continue,
        };
        let age = match now.duration_since(modified) {
            Ok(age) => age,
            Err(_) => continue,
        };
        if age < ORPHAN_TEMP_MAX_AGE {
            continue;
        }

        // Повторно проверяем файл и его timestamp непосредственно перед удалением.
        match fs::symlink_metadata(&path) {
            Ok(current) if current.file_type().is_file() => {
                if current.modified().ok() != Some(modified) {
                    continue;
                }
                fs::remove_file(&path).context("Удаление старого orphan persistent unit entry")?;
                removed = removed.saturating_add(1);
            }
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).context("Повторная проверка orphan unit entry"),
        }
    }
    Ok(removed)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

/// Публикует immutable content-key entry через temp + fsync + rename.
pub fn write_entry<T: Serialize>(directory: &Path, cache_key: &str, payload: &T) -> Result<PathBuf> {
    validate_cache_key(cache_key)?;
    let bytes = encode_entry(cache_key, payload)?;
    if bytes.len() as u64 > entry_size_limit(cache_key) {
        return Err(anyhow!("Persistent cache entry превышает лимит размера"));
    }
    ensure_real_cache_directory(directory)?;
    let target = entry_path(directory, cache_key);
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_file() => {
            if cache_key == "manifest" {
                // Manifest является изменяемым индексом; unit entries остаются immutable.
            } else if let Some(existing) = read_entry::<Value>(directory, cache_key)? {
                let requested: PersistentCacheEnvelope = serde_json::from_slice(&bytes)
                    .context("Проверка повторной записи cache entry")?;
                if existing == requested.payload {
                    return Ok(target);
                }
                return Err(anyhow!("Persistent cache key уже занят другим payload"));
            } else {
                fs::remove_file(&target).with_context(|| {
                    format!("Удаление повреждённой cache entry {}", target.display())
                })?;
            }
        }
        Ok(_) => return Err(anyhow!("Cache entry path не должен быть symlink или special file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("Проверка существующей cache entry"),
    }

    let (temp_path, mut file) = create_temp_file(directory, cache_key)?;
    let result = (|| -> Result<()> {
        file.write_all(&bytes).context("Запись persistent cache entry")?;
        file.sync_all().context("Синхронизация persistent cache entry")?;
        drop(file);
        // std::fs::rename публикует полностью записанный файл поверх manifest.
        fs::rename(&temp_path, &target).with_context(|| {
            format!("Атомарная публикация cache entry {}", target.display())
        })?;
        sync_directory(directory)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result?;
    Ok(target)
}

/// Удаляет только давно оставшиеся temp-файлы.
///
/// Свежий temp может принадлежать другой одновременно работающей копии редактора,
/// поэтому cleanup не трогает файлы моложе 24 часов и не следует symlink-ам.
pub fn cleanup_orphan_temp_files(directory: &Path) -> Result<usize> {
    let directory_metadata = match fs::symlink_metadata(directory) {
        Ok(metadata) if metadata.file_type().is_dir() => metadata,
        Ok(_) => return Ok(0),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error).context("Проверка persistent cache directory"),
    };
    let _ = directory_metadata;

    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error).context("Чтение persistent cache directory"),
    };
    let now = SystemTime::now();
    let mut removed = 0usize;

    for entry in entries {
        let entry = entry.context("Чтение cache directory entry")?;
        if !entry.file_type().context("Тип cache directory entry")?.is_file() {
            continue;
        }

        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(".samp-cache-") || !name.ends_with(".tmp") {
            continue;
        }

        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => metadata,
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).context("Проверка orphan cache temp file"),
        };
        let modified = match metadata.modified() {
            Ok(modified) => modified,
            Err(_) => continue,
        };
        let age = match now.duration_since(modified) {
            Ok(age) => age,
            Err(_) => continue,
        };
        if age < ORPHAN_TEMP_MAX_AGE {
            continue;
        }

        // Повторная lstat-проверка закрывает подмену файла между readdir и удалением.
        match fs::symlink_metadata(&path) {
            Ok(current) if current.file_type().is_file() => {
                if current.modified().ok() != Some(modified) {
                    continue;
                }
                fs::remove_file(&path).context("Удаление orphan cache temp file")?;
                removed = removed.saturating_add(1);
            }
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).context("Повторная проверка orphan temp file"),
        }
    }

    Ok(removed)
}

fn entry_size_limit(cache_key: &str) -> u64 {
    if cache_key == "manifest" {
        MAX_MANIFEST_BYTES
    } else {
        MAX_ENTRY_BYTES
    }
}

/// Проверяет, что после open был получен тот же regular file, который прошёл lstat.
fn same_file_identity(
    path_metadata: &std::fs::Metadata,
    opened_metadata: &std::fs::Metadata,
) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        path_metadata.dev() == opened_metadata.dev()
            && path_metadata.ino() == opened_metadata.ino()
    }

    // В stable Rust для Windows volume_serial_number/file_index пока недоступны.
    // Сверяем размер и время модификации, а целостность содержимого дополнительно
    // подтверждается checksum envelope и проверкой unit_id/fingerprint вызывающим кодом.
    #[cfg(not(unix))]
    {
        path_metadata.len() == opened_metadata.len()
            && path_metadata.modified().ok() == opened_metadata.modified().ok()
    }
}

fn is_valid_checksum(checksum: &str) -> bool {
    let Some(hex) = checksum.strip_prefix("fnv1a64-") else {
        return false;
    };
    hex.len() == 16 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn ensure_real_cache_directory(directory: &Path) -> Result<()> {
    match fs::symlink_metadata(directory) {
        Ok(metadata) if metadata.file_type().is_dir() => return Ok(()),
        Ok(_) => {
            return Err(anyhow!(
                "Persistent cache directory не должен быть symlink или special file"
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| {
                format!("Проверка persistent cache directory {}", directory.display())
            });
        }
    }

    // Кэш создаётся одним уровнем внутри уже существующего доверенного parent.
    // create_dir_all здесь запрещён: он мог бы пройти через подменённый symlink-parent.
    let parent = directory.parent().ok_or_else(|| {
        anyhow!("Persistent cache directory должен иметь существующий parent")
    })?;
    let parent_metadata = fs::symlink_metadata(parent)
        .with_context(|| format!("Проверка parent каталога {}", parent.display()))?;
    if !parent_metadata.file_type().is_dir() {
        return Err(anyhow!(
            "Parent persistent cache directory не должен быть symlink или special file"
        ));
    }

    match fs::create_dir(directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => {
            return Err(error).with_context(|| {
                format!("Создание persistent cache directory {}", directory.display())
            });
        }
    }

    let metadata = fs::symlink_metadata(directory)
        .with_context(|| format!("Повторная проверка {}", directory.display()))?;
    if !metadata.file_type().is_dir() {
        return Err(anyhow!(
            "Persistent cache directory был подменён во время создания"
        ));
    }
    Ok(())
}

fn entry_path(directory: &Path, cache_key: &str) -> PathBuf {
    directory.join(format!("{cache_key}.json"))
}

fn create_temp_file(directory: &Path, cache_key: &str) -> Result<(PathBuf, File)> {
    for _ in 0..32 {
        let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(
            ".samp-cache-{}-{sequence}-{cache_key}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).context("Создание временного cache entry"),
        }
    }
    Err(anyhow!("Не удалось выделить уникальный временный cache файл"))
}

fn sync_directory(directory: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(directory)
        .and_then(|directory| directory.sync_all())
        .context("Синхронизация persistent cache directory")?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

fn checksum(bytes: &[u8]) -> String {
    // FNV-1a обнаруживает случайное повреждение, но не является криптографической подписью.
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("fnv1a64-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{
        cleanup_orphan_temp_files, decode_entry, encode_entry, read_entry, validate_cache_key,
        read_manifest, read_unit_entry, stage_unit_entry, unit_entry_key, write_entry,
        write_manifest, prune_cache_entries, PersistentCacheManifest,
        PERSISTENT_CACHE_FORMAT_VERSION,
    };

    static TEST_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn test_directory() -> PathBuf {
        let sequence = TEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "samp-engine-persistent-cache-test-{}-{sequence}",
            std::process::id()
        ))
    }

    #[test]
    fn persistent_entry_round_trips_payload_and_rejects_wrong_key() {
        let payload = vec!["function:sample".to_string(), "Pawn source".to_string()];
        let bytes = encode_entry("unit-abc123", &payload).expect("Encode");
        let decoded: Vec<String> = decode_entry("unit-abc123", &bytes).expect("Decode");
        assert_eq!(decoded, payload);
        assert!(decode_entry::<Vec<String>>("another-key", &bytes).is_err());
    }

    #[test]
    fn persistent_entry_detects_payload_corruption() {
        let bytes = encode_entry("unit-corrupt", &vec!["valid", "payload"]).expect("Encode");
        let mut envelope: serde_json::Value =
            serde_json::from_slice(&bytes).expect("Parse envelope");
        envelope["payload"][0] = serde_json::Value::String("tampered".to_string());
        let corrupted = serde_json::to_vec(&envelope).expect("Serialize corrupted envelope");
        assert!(decode_entry::<Vec<String>>("unit-corrupt", &corrupted).is_err());
    }

    #[test]
    fn cache_key_rejects_path_traversal_and_unsafe_characters() {
        for key in ["", ".", "..", "../outside", "folder/unit", "unit key", "unit.json"] {
            assert!(validate_cache_key(key).is_err(), "Rejected key: {key}");
        }
        assert!(validate_cache_key("function-fn_123.v1").is_ok());
    }

    #[test]
    fn persistent_backend_unit_round_trips_through_manifest() {
        let directory = test_directory();
        let mut manifest = PersistentCacheManifest::default();
        let generated = crate::visual::compiler::backend::PawnGeneratedSource {
            source_map_version: 2,
            code: "stock PersistentUnit() {}".to_string(),
            source_map: Vec::new(),
            diagnostics: Vec::new(),
            optimization_report: crate::visual::compiler::optimization::OptimizationReport::default(),
        };

        stage_unit_entry(
            &directory,
            &mut manifest,
            "function:persistent",
            "fp-persistent",
            &generated,
        ).expect("Stage backend unit");
        write_manifest(&directory, &manifest).expect("Publish manifest");

        let loaded = read_manifest(&directory)
            .expect("Read manifest")
            .expect("Compatible manifest");
        assert_eq!(
            read_unit_entry(&directory, &loaded, "function:persistent", "fp-persistent")
                .expect("Read persistent unit"),
            Some(generated)
        );
        assert_eq!(
            read_unit_entry(&directory, &loaded, "function:persistent", "different-fingerprint")
                .expect("Fingerprint mismatch"),
            None
        );
        let expected_key = unit_entry_key("function:persistent", "fp-persistent");
        assert_eq!(loaded.entries.keys().next().map(String::as_str), Some(expected_key.as_str()));

        fs::remove_dir_all(directory).expect("Remove directory");
    }

    #[test]
    fn persistent_cache_directory_rejects_symlinked_internal_directory() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let root = test_directory();
            let outside = test_directory();
            fs::create_dir_all(&root).expect("Create project root");
            fs::create_dir_all(&outside).expect("Create outside directory");
            symlink(&outside, root.join(".samp_engine")).expect("Create symlink");
            assert!(super::prepare_project_cache_directory(&root).is_err());
            fs::remove_dir_all(root).expect("Remove project root");
            fs::remove_dir_all(outside).expect("Remove outside directory");
        }
    }

    #[test]
    fn manifest_replacement_publishes_the_latest_index() {
        let directory = test_directory();
        let mut manifest = PersistentCacheManifest::default();
        write_manifest(&directory, &manifest).expect("Write initial manifest");
        let entry_key = unit_entry_key("function:first", "fp-first");
        manifest.entries.insert(
            entry_key,
            super::PersistentCacheEntryMetadata {
                unit_id: "function:first".to_string(),
                fingerprint: "fp-first".to_string(),
                payload_bytes: 12,
                checksum: "fnv1a64-0000000000000000".to_string(),
            },
        );
        write_manifest(&directory, &manifest).expect("Replace manifest");
        assert_eq!(read_manifest(&directory).expect("Read latest manifest"), Some(manifest));
        fs::remove_dir_all(directory).expect("Remove directory");
    }

    #[test]
    fn manifest_reader_rejects_files_over_manifest_size_limit() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create cache directory");
        fs::write(
            directory.join("manifest.json"),
            vec![b'x'; super::MAX_MANIFEST_BYTES as usize + 1],
        ).expect("Write oversized manifest");

        assert!(
            read_manifest(&directory).is_err(),
            "Oversized manifest должен попадать в Recovery Diagnostics"
        );
        fs::remove_dir_all(directory).expect("Remove cache directory");
    }

    #[test]
    fn pruning_enforces_global_entry_limit_and_preserves_retained_keys() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create cache directory");
        let mut manifest = PersistentCacheManifest::default();
        let mut retained_keys = std::collections::BTreeSet::new();

        for index in 0..=super::MAX_CACHE_ENTRIES {
            let unit_id = format!("function:prune-{index}");
            let fingerprint = format!("fp-prune-{index}");
            let key = unit_entry_key(&unit_id, &fingerprint);
            if index == 0 {
                retained_keys.insert(key.clone());
            }
            manifest.entries.insert(
                key,
                super::PersistentCacheEntryMetadata {
                    unit_id,
                    fingerprint,
                    payload_bytes: 32,
                    checksum: "fnv1a64-0000000000000000".into(),
                },
            );
        }

        assert!(!manifest.is_compatible());
        let first_eviction = manifest.entries.keys()
            .find(|key| !retained_keys.contains(*key))
            .cloned()
            .expect("A non-retained entry must be available");
        write_entry(&directory, &first_eviction, &"obsolete payload")
            .expect("Write evicted cache entry");

        let removed = super::prune_cache_entries(
            &directory,
            &mut manifest,
            &retained_keys,
        ).expect("Prune cache manifest");

        assert_eq!(removed, 1);
        assert!(!directory.join(format!("{first_eviction}.json")).exists());
        assert_eq!(manifest.entries.len(), super::MAX_CACHE_ENTRIES);
        assert!(retained_keys.iter().all(|key| manifest.entries.contains_key(key)));
        assert!(manifest.is_compatible());

        fs::remove_dir_all(directory).expect("Remove cache directory");
    }

    #[test]
    fn corrupted_unit_entry_is_reported_as_recovery_error() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create cache directory");

        let unit_id = "function:corrupted-unit";
        let fingerprint = "fp-corrupted-unit";
        let generated = crate::visual::compiler::backend::PawnGeneratedSource {
            source_map_version: 2,
            code: "public OnGameModeInit() {}".to_string(),
            source_map: Vec::new(),
            diagnostics: Vec::new(),
            optimization_report: Default::default(),
        };
        let mut manifest = PersistentCacheManifest::default();
        stage_unit_entry(
            &directory,
            &mut manifest,
            unit_id,
            fingerprint,
            &generated,
        )
        .expect("Stage valid unit");

        let key = unit_entry_key(unit_id, fingerprint);
        fs::write(directory.join(format!("{key}.json")), b"{ corrupted unit envelope")
            .expect("Corrupt staged unit");

        assert!(
            read_unit_entry(&directory, &manifest, unit_id, fingerprint).is_err(),
            "Corrupt unit entry must be visible to Recovery Diagnostics"
        );

        fs::remove_dir_all(directory).expect("Remove cache directory");
    }

    #[test]
    fn pruning_preserves_recent_orphans_owned_by_concurrent_writers() {
        use std::time::{Duration, SystemTime};

        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create cache directory");

        let recent_key = unit_entry_key("function:recent-orphan", "fp-recent");
        let stale_key = unit_entry_key("function:stale-orphan", "fp-stale");
        write_entry(&directory, &recent_key, &"recent writer payload")
            .expect("Write recent orphan");
        write_entry(&directory, &stale_key, &"stale writer payload")
            .expect("Write stale orphan");

        let stale_path = directory.join(format!("{stale_key}.json"));
        let stale_file = fs::OpenOptions::new()
            .write(true)
            .open(&stale_path)
            .expect("Open stale orphan");
        let old_time = SystemTime::now() - Duration::from_secs(3 * 24 * 60 * 60);
        stale_file
            .set_times(std::fs::FileTimes::new().set_modified(old_time))
            .expect("Age stale orphan");

        let mut manifest = PersistentCacheManifest::default();
        let removed = prune_cache_entries(
            &directory,
            &mut manifest,
            &std::collections::BTreeSet::new(),
        )
        .expect("Prune orphan cache entries");

        assert_eq!(removed, 1);
        assert!(
            directory.join(format!("{recent_key}.json")).exists(),
            "Свежий orphan может принадлежать параллельному writer и не удаляется"
        );
        assert!(
            !stale_path.exists(),
            "Старый orphan должен удаляться для ограничения роста кэша"
        );

        fs::remove_dir_all(directory).expect("Remove cache directory");
    }

    #[test]
    fn manifest_defaults_to_current_compatibility_contract() {
        let manifest = PersistentCacheManifest::default();
        assert!(manifest.is_compatible());
        assert_eq!(manifest.format_version, PERSISTENT_CACHE_FORMAT_VERSION);
        assert!(manifest.entries.is_empty());
    }

    #[test]
    fn manifest_is_persisted_with_version_contract() {
        let directory = test_directory();
        let manifest = PersistentCacheManifest::default();
        write_manifest(&directory, &manifest).expect("Write manifest");
        assert_eq!(read_manifest(&directory).expect("Read manifest"), Some(manifest));
        fs::remove_dir_all(directory).expect("Remove directory");
    }

    #[test]
    fn corrupted_manifest_is_reported_instead_of_being_silently_treated_as_missing() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create cache directory");
        fs::write(directory.join("manifest.json"), b"{ broken manifest")
            .expect("Write corrupted manifest");

        assert!(
            read_manifest(&directory).is_err(),
            "Существующий повреждённый manifest должен сообщать о восстановлении"
        );

        fs::remove_dir_all(directory).expect("Remove cache directory");
    }

    #[test]
    fn incompatible_persisted_manifest_is_treated_as_cache_miss() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create directory");
        let mut manifest = PersistentCacheManifest::default();
        manifest.fingerprint_version = manifest.fingerprint_version.saturating_add(1);
        write_entry(&directory, "manifest", &manifest).expect("Write old manifest");
        assert_eq!(read_manifest(&directory).expect("Read incompatible manifest"), None);
        fs::remove_dir_all(directory).expect("Remove directory");
    }

    #[test]
    fn manifest_rejects_untrusted_entry_keys_before_path_resolution() {
        let mut manifest = PersistentCacheManifest::default();
        manifest.entries.insert(
            "../outside".to_string(),
            super::PersistentCacheEntryMetadata {
                unit_id: "function:outside".to_string(),
                fingerprint: "fp-outside".to_string(),
                payload_bytes: 1,
                checksum: "fnv1a64-0000000000000000".to_string(),
            },
        );
        assert!(!manifest.is_compatible());
    }

    #[test]
    fn manifest_rejects_invalid_checksum_and_oversized_identity_fields() {
        let mut manifest = PersistentCacheManifest::default();
        let unit_id = "function:invalid-checksum";
        let fingerprint = "fp-invalid";
        let key = unit_entry_key(unit_id, fingerprint);
        manifest.entries.insert(
            key,
            super::PersistentCacheEntryMetadata {
                unit_id: unit_id.into(),
                fingerprint: fingerprint.into(),
                payload_bytes: 16,
                checksum: "not-a-checksum".into(),
            },
        );
        assert!(!manifest.is_compatible());

        let mut manifest = PersistentCacheManifest::default();
        let unit_id = "x".repeat(super::MAX_UNIT_ID_BYTES + 1);
        let fingerprint = "fp-long";
        let key = unit_entry_key(&unit_id, fingerprint);
        manifest.entries.insert(
            key,
            super::PersistentCacheEntryMetadata {
                unit_id,
                fingerprint: fingerprint.into(),
                payload_bytes: 16,
                checksum: "fnv1a64-0000000000000000".into(),
            },
        );
        assert!(!manifest.is_compatible());
    }

    #[test]
    fn manifest_enforces_entry_count_and_total_payload_budgets() {
        let mut too_many_entries = PersistentCacheManifest::default();
        for index in 0..=super::MAX_CACHE_ENTRIES {
            let unit_id = format!("function:{index}");
            let fingerprint = format!("fp-{index}");
            let key = unit_entry_key(&unit_id, &fingerprint);
            too_many_entries.entries.insert(
                key,
                super::PersistentCacheEntryMetadata {
                    unit_id,
                    fingerprint,
                    payload_bytes: 1,
                    checksum: "fnv1a64-0000000000000000".into(),
                },
            );
        }
        assert!(!too_many_entries.is_compatible());

        let mut too_many_bytes = PersistentCacheManifest::default();
        for index in 0..9 {
            let unit_id = format!("function:large-{index}");
            let fingerprint = format!("fp-large-{index}");
            let key = unit_entry_key(&unit_id, &fingerprint);
            too_many_bytes.entries.insert(
                key,
                super::PersistentCacheEntryMetadata {
                    unit_id,
                    fingerprint,
                    payload_bytes: super::MAX_ENTRY_BYTES,
                    checksum: "fnv1a64-0000000000000000".into(),
                },
            );
        }
        assert!(!too_many_bytes.is_compatible());
    }

    #[test]
    fn manifest_size_is_bounded_separately_from_unit_payloads() {
        let oversized = "x".repeat(super::MAX_MANIFEST_BYTES as usize + 1);
        assert!(super::encode_entry("manifest", &oversized).is_err());
        assert!(super::encode_entry("unit-oversized", &oversized).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn cache_writer_rejects_symlinked_cache_directory() {
        use std::os::unix::fs::symlink;

        let root = test_directory();
        let outside = test_directory();
        fs::create_dir_all(&root).expect("Create root");
        fs::create_dir_all(&outside).expect("Create outside");
        let linked = root.join("linked-cache");
        symlink(&outside, &linked).expect("Create cache directory symlink");

        assert!(write_entry(&linked, "unit-blocked", &"payload").is_err());
        assert!(!outside.join("unit-blocked.json").exists());

        fs::remove_dir_all(root).expect("Remove root");
        fs::remove_dir_all(outside).expect("Remove outside");
    }

    #[cfg(unix)]
    #[test]
    fn cache_reader_rejects_symlinked_entry_without_following_it() {
        use std::os::unix::fs::symlink;

        let directory = test_directory();
        let outside = test_directory();
        fs::create_dir_all(&directory).expect("Create cache directory");
        fs::create_dir_all(&outside).expect("Create outside directory");
        fs::write(outside.join("payload.json"), b"outside").expect("Write outside payload");
        symlink(outside.join("payload.json"), directory.join("unit-linked.json"))
            .expect("Create cache entry symlink");

        assert_eq!(
            read_entry::<String>(&directory, "unit-linked").expect("Read symlinked entry"),
            None
        );
        assert_eq!(
            fs::read(outside.join("payload.json")).expect("Read original payload"),
            b"outside"
        );

        fs::remove_dir_all(directory).expect("Remove cache directory");
        fs::remove_dir_all(outside).expect("Remove outside directory");
    }

    #[cfg(unix)]
    #[test]
    fn cache_reader_rejects_symlinked_cache_directory() {
        use std::os::unix::fs::symlink;

        let root = test_directory();
        let outside = test_directory();
        fs::create_dir_all(&root).expect("Create root");
        fs::create_dir_all(&outside).expect("Create outside");
        write_entry(&outside, "unit-safe", &"payload").expect("Write outside entry");
        let linked = root.join("linked-cache");
        symlink(&outside, &linked).expect("Create cache directory symlink");

        assert_eq!(
            read_entry::<String>(&linked, "unit-safe").expect("Read linked directory"),
            None
        );
        fs::remove_dir_all(root).expect("Remove root");
        fs::remove_dir_all(outside).expect("Remove outside");
    }

    #[test]
    fn read_entry_rejects_non_file_cache_entries() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create cache directory");
        fs::create_dir(directory.join("unit-directory.json")).expect("Create directory in place");
        assert_eq!(
            read_entry::<String>(&directory, "unit-directory").expect("Read directory entry"),
            None
        );
        fs::remove_dir_all(directory).expect("Remove cache directory");
    }

    #[test]
    fn incompatible_manifest_is_rejected_without_touching_entries() {
        let mut manifest = PersistentCacheManifest::default();
        manifest.source_map_version = manifest.source_map_version.saturating_add(1);
        assert!(!manifest.is_compatible());
    }

    #[test]
    fn persistent_store_writes_and_reads_entry() {
        let directory = test_directory();
        let payload = vec!["first".to_string(), "second".to_string()];
        let path = write_entry(&directory, "unit-atomic", &payload).expect("Write entry");
        assert!(path.is_file());
        assert_eq!(
            read_entry::<Vec<String>>(&directory, "unit-atomic").expect("Read entry"),
            Some(payload)
        );
        fs::remove_dir_all(directory).expect("Remove directory");
    }

    #[test]
    fn corrupt_or_missing_entries_fall_back_to_cache_miss() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create directory");
        fs::write(directory.join("unit-broken.json"), b"{ truncated").expect("Write corrupt");
        assert_eq!(
            read_entry::<serde_json::Value>(&directory, "unit-missing").expect("Missing"),
            None
        );
        assert_eq!(
            read_entry::<serde_json::Value>(&directory, "unit-broken").expect("Corrupt"),
            None
        );
        fs::remove_dir_all(directory).expect("Remove directory");
    }

    #[test]
    fn orphan_temp_cleanup_removes_only_old_owned_temp_files() {
        use std::time::{Duration, SystemTime};

        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create directory");

        let abandoned = directory.join(".samp-cache-abandoned.tmp");
        fs::write(&abandoned, b"partial").expect("Write orphan");
        let old_time = SystemTime::now() - Duration::from_secs(3 * 24 * 60 * 60);
        let old_file = fs::OpenOptions::new()
            .write(true)
            .open(&abandoned)
            .expect("Open orphan temp");
        old_file.set_times(
            std::fs::FileTimes::new().set_modified(old_time)
        ).expect("Age orphan temp");

        let active = directory.join(".samp-cache-active.tmp");
        fs::write(&active, b"active writer").expect("Write active temp");
        fs::write(directory.join("keep.json"), b"keep").expect("Write stable");
        fs::write(directory.join("other.tmp"), b"keep").expect("Write unrelated");

        assert_eq!(cleanup_orphan_temp_files(&directory).expect("Cleanup"), 1);
        assert!(!abandoned.exists());
        assert!(active.exists(), "Свежий temp другого writer нельзя удалять");
        assert!(directory.join("keep.json").exists());
        assert!(directory.join("other.tmp").exists());

        fs::remove_dir_all(directory).expect("Remove directory");
    }

    #[test]
    fn orphan_temp_cleanup_leaves_recent_writer_files_untouched() {
        let directory = test_directory();
        fs::create_dir_all(&directory).expect("Create directory");
        let active = directory.join(".samp-cache-active.tmp");
        fs::write(&active, b"active writer").expect("Write active temp");

        assert_eq!(cleanup_orphan_temp_files(&directory).expect("Cleanup"), 0);
        assert!(active.exists());

        fs::remove_dir_all(directory).expect("Remove directory");
    }
}
