//! Ограниченный LRU-кеш CPU-ресурсов GTA.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::io::{Read, Write};
use std::sync::{OnceLock, RwLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;


/// Текущий корень кеша активного проекта. Изменяется только при старте/переключении проекта.
static PROJECT_CACHE_ROOT: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
static TEMP_CACHE_ID: AtomicU64 = AtomicU64::new(1);
const DISK_CACHE_MAGIC: &[u8; 8] = b"SMPCACH1";
const DISK_CACHE_HEADER_SIZE: usize = 16;

/// Создаёт один каталог кеша, запрещая symlink и объекты файловой системы другого типа.
fn ensure_cache_directory(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let path = parent.join(name);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(format!("Каталог кеша {} должен быть обычной директорией", path.display()));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(&path)
                .map_err(|error| format!("Не удалось создать каталог кеша {}: {error}", path.display()))?;
        }
        Err(error) => return Err(format!("Не удалось проверить каталог кеша {}: {error}", path.display())),
    }
    Ok(path)
}

/// Настраивает постоянное хранилище активного проекта:
/// .samp_engine/cache/{meshes,textures,catalog,thumbnails}.
pub fn configure_project_cache(project_root: Option<&Path>) -> Result<(), String> {
    let slot = PROJECT_CACHE_ROOT.get_or_init(|| RwLock::new(None));
    let Some(project_root) = project_root else {
        *slot.write().map_err(|error| error.to_string())? = None;
        return Ok(());
    };

    let root = project_root.canonicalize()
        .map_err(|error| format!("Не удалось определить корень проекта для кеша: {error}"))?;
    if !root.is_dir() {
        return Err("Корень проекта для кеша не является директорией".into());
    }

    let metadata = ensure_cache_directory(&root, ".samp_engine")?;
    let cache = ensure_cache_directory(&metadata, "cache")?;
    for namespace in ["meshes", "textures", "catalog", "thumbnails"] {
        ensure_cache_directory(&cache, namespace)?;
    }

    // Метаданные помогают безопасно менять формат кеша между версиями приложения.
    let manifest = serde_json::json!({
        "schemaVersion": 1,
        "format": "samp-engine-asset-cache",
        "directories": ["meshes", "textures", "catalog", "thumbnails"],
        "legacyDirectories": ["meshs"]
    });
    let manifest_path = cache.join("cache.json");
    let manifest_temp = cache.join(format!("cache.json.{}.tmp", std::process::id()));
    std::fs::write(&manifest_temp, serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?)
        .map_err(|error| format!("Не удалось записать метаданные кеша: {error}"))?;
    if manifest_path.exists() {
        let _ = std::fs::remove_file(&manifest_path);
    }
    std::fs::rename(&manifest_temp, &manifest_path)
        .map_err(|error| format!("Не удалось обновить метаданные кеша: {error}"))?;

    *slot.write().map_err(|error| error.to_string())? = Some(cache);
    Ok(())
}

/// Возвращает безопасный путь бинарной записи. Ключ преобразуется в хеш, а не в имя файла.
fn disk_cache_path(namespace: &str, key: &str) -> Option<PathBuf> {
    if !matches!(namespace, "meshes" | "meshs" | "textures" | "catalog" | "thumbnails") {
        return None;
    }
    let root = PROJECT_CACHE_ROOT.get()?.read().ok()?.clone()?;
    // Старое имя meshs оставляем алиасом, чтобы не потерять уже созданные кеши.
    let directory_name = if namespace == "meshs" { "meshes" } else { namespace };
    let directory = root.join(directory_name);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    Some(directory.join(format!("{:016x}.bin", hasher.finish())))
}

/// Читает запись кеша с проверкой формата и верхнего лимита размера.
pub fn read_disk_cache(namespace: &str, key: &str, max_bytes: u64) -> Option<Vec<u8>> {
    let path = disk_cache_path(namespace, key)?;
    let result = (|| -> Option<Vec<u8>> {
        let metadata = std::fs::symlink_metadata(&path).ok()?;
        if metadata.file_type().is_symlink() || !metadata.is_file()
            || metadata.len() < DISK_CACHE_HEADER_SIZE as u64
            || metadata.len() > max_bytes.saturating_add(DISK_CACHE_HEADER_SIZE as u64)
        {
            return None;
        }

        let mut file = std::fs::File::open(&path).ok()?;
        let mut header = [0u8; DISK_CACHE_HEADER_SIZE];
        file.read_exact(&mut header).ok()?;
        if &header[..8] != DISK_CACHE_MAGIC {
            return None;
        }
        let payload_len = u64::from_le_bytes(header[8..16].try_into().ok()?);
        if payload_len > max_bytes || payload_len != metadata.len().saturating_sub(DISK_CACHE_HEADER_SIZE as u64) {
            return None;
        }

        let mut payload = vec![0u8; usize::try_from(payload_len).ok()?];
        file.read_exact(&mut payload).ok()?;
        Some(payload)
    })();

    if result.is_none() {
        // Повреждённую запись удаляем, чтобы следующая успешная загрузка могла её пересоздать.
        if let Ok(metadata) = std::fs::symlink_metadata(&path) {
            if metadata.is_file() && !metadata.file_type().is_symlink() {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    result
}

/// Атомарно записывает бинарный кеш. Ошибка кеширования не должна ломать загрузку ресурса.
pub fn write_disk_cache(namespace: &str, key: &str, payload: &[u8], max_bytes: usize) {
    if payload.is_empty() || payload.len() > max_bytes {
        return;
    }
    let Some(path) = disk_cache_path(namespace, key) else { return; };
    let Some(parent) = path.parent() else { return; };
    let id = TEMP_CACHE_ID.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(".{}.{}.{}.tmp", std::process::id(), id, namespace));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(DISK_CACHE_MAGIC)?;
        file.write_all(&(payload.len() as u64).to_le_bytes())?;
        file.write_all(payload)?;
        file.sync_all()?;
        match std::fs::rename(&temp, &path) {
            Ok(()) => Ok(()),
            Err(_error) if path.exists() => {
                // Другой поток уже создал тот же неизменяемый ключ — его запись сохраняем.
                let _ = std::fs::remove_file(&temp);
                Ok(())
            }
            Err(error) => Err(error),
        }
    })();

    if write_result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

/// Один элемент LRU с оценкой занимаемой памяти.
struct CacheEntry<V> {
    value: V,
    weight: usize,
    last_used: u64,
}

/// Кеш с жёстким лимитом памяти: при заполнении удаляются самые давно использованные записи.
pub struct WeightedLruCache<K, V> {
    entries: HashMap<K, CacheEntry<V>>,
    max_weight: usize,
    current_weight: usize,
    clock: u64,
}

impl<K, V> WeightedLruCache<K, V>
where
    K: Eq + Hash + Clone,
    V: Clone,
{
    pub fn new(max_weight: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_weight,
            current_weight: 0,
            clock: 0,
        }
    }

    pub fn get(&mut self, key: &K) -> Option<V> {
        self.clock = self.clock.saturating_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.clock;
        Some(entry.value.clone())
    }

    pub fn insert(&mut self, key: K, value: V, weight: usize) {
        if weight == 0 || weight > self.max_weight {
            return;
        }

        if let Some(previous) = self.entries.remove(&key) {
            self.current_weight = self.current_weight.saturating_sub(previous.weight);
        }

        while self.current_weight.saturating_add(weight) > self.max_weight {
            let oldest = self.entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());

            let Some(oldest_key) = oldest else {
                break;
            };

            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.current_weight = self.current_weight.saturating_sub(removed.weight);
            }
        }

        self.clock = self.clock.saturating_add(1);
        self.current_weight = self.current_weight.saturating_add(weight);
        self.entries.insert(key, CacheEntry {
            value,
            weight,
            last_used: self.clock,
        });
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Отпечаток файлов models/: изменение DFF/TXD/IMG автоматически инвалидирует CPU-кеш.
pub fn model_sources_fingerprint(root: &Path) -> String {
    let models = root.join("models");
    let mut records = Vec::new();

    if let Ok(entries) = std::fs::read_dir(&models) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_symlink() || !file_type.is_file() {
                continue;
            }

            let extension = path.extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase);

            if !matches!(extension.as_deref(), Some("dff" | "txd" | "img")) {
                continue;
            }

            let Ok(metadata) = entry.metadata() else {
                continue;
            };

            let modified = metadata.modified()
                .ok()
                .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
                .map(|value| value.as_nanos())
                .unwrap_or_default();

            let name = path.file_name()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();

            records.push((name, metadata.len(), modified));
        }
    }

    records.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    records.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::WeightedLruCache;

    #[test]
    fn cache_returns_cloned_values_and_evicts_least_recently_used() {
        let mut cache = WeightedLruCache::new(6usize);
        cache.insert("a", vec![1u8, 2], 2);
        cache.insert("b", vec![3u8, 4], 2);

        assert_eq!(cache.get(&"a"), Some(vec![1, 2]));

        cache.insert("c", vec![5u8, 6, 7], 3);

        assert_eq!(cache.get(&"a"), Some(vec![1, 2]));
        assert_eq!(cache.get(&"b"), None);
        assert_eq!(cache.get(&"c"), Some(vec![5, 6, 7]));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn cache_does_not_store_items_larger_than_its_budget() {
        let mut cache = WeightedLruCache::new(4usize);
        cache.insert("large", vec![0u8; 5], 5);

        assert_eq!(cache.get(&"large"), None);
        assert_eq!(cache.len(), 0);
    }
}
