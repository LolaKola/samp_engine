//! Ограниченный LRU-кеш CPU-ресурсов GTA.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::UNIX_EPOCH;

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
