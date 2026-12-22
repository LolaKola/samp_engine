//! Ограниченный кэш результатов Rust Visual Compiler.
//!
//! Ключом служит точный исходный JSON: коллизия хеша не может вернуть
//! Pawn-код от другого VisualProject. Кэшируются только успешные сборки.

use std::collections::VecDeque;
use std::mem::size_of;
use std::sync::{Mutex, OnceLock};

use super::backend::{PawnGeneratedSource, PawnSourceMapping};

const MAX_CACHE_ENTRIES: usize = 16;
const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_UNIT_CACHE_ENTRIES: usize = 256;
const MAX_UNIT_CACHE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
struct CacheEntry {
    input: String,
    semantic_fingerprint: String,
    output: PawnGeneratedSource,
    weight: usize,
}

#[derive(Debug, Clone)]
struct UnitCacheEntry {
    unit_id: String,
    fingerprint: String,
    generated: PawnGeneratedSource,
    weight: usize,
}

/// Счётчики работы bounded unit cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct UnitCacheStats {
    pub(super) hits: u64,
    pub(super) misses: u64,
    pub(super) insertions: u64,
    pub(super) evictions: u64,
    pub(super) invalid_entries: u64,
    pub(super) persistent_hits: u64,
    pub(super) persistent_misses: u64,
    pub(super) persistent_writes: u64,
    pub(super) persistent_invalid_entries: u64,
    pub(super) entries: usize,
    pub(super) bytes: usize,
}

#[derive(Debug, Default)]
struct CacheState {
    entries: VecDeque<CacheEntry>,
    total_bytes: usize,
    unit_entries: VecDeque<UnitCacheEntry>,
    unit_total_bytes: usize,
    unit_stats: UnitCacheStats,
}

static COMPILER_CACHE: OnceLock<Mutex<CacheState>> = OnceLock::new();

fn cache_state() -> &'static Mutex<CacheState> {
    COMPILER_CACHE.get_or_init(|| Mutex::new(CacheState::default()))
}

fn entry_weight(input: &str, output: &PawnGeneratedSource) -> usize {
    let source_map_bytes = output
        .source_map
        .iter()
        .map(mapping_weight)
        .fold(0usize, usize::saturating_add);

    // Учитываем не только Pawn и SourceMap, но и diagnostics/optimization trace:
    // иначе крупный отчёт оптимизатора обходил общий memory budget.
    let metadata_bytes = serde_json::to_vec(&(&output.diagnostics, &output.optimization_report))
        .map_or(0, |serialized| serialized.len());

    input
        .len()
        .saturating_add(output.code.len())
        .saturating_add(source_map_bytes)
        .saturating_add(metadata_bytes)
        .saturating_add(size_of::<u8>())
}

fn mapping_weight(mapping: &PawnSourceMapping) -> usize {
    size_of::<PawnSourceMapping>()
        .saturating_add(mapping.operation_id.graph_id.len())
        .saturating_add(mapping.operation_id.node_id.len())
        .saturating_add(mapping.source_graph_id.len())
        .saturating_add(mapping.source_node_id.len())
}

/// Извлекает результат и перемещает запись в начало LRU-очереди.
///
/// При отравленной Mutex компилятор продолжает работать без кэша.
pub(super) fn cache_get(input: &str) -> Option<PawnGeneratedSource> {
    let mut state = cache_state().lock().ok()?;
    let index = state.entries.iter().position(|entry| entry.input == input)?;
    let entry = state.entries.remove(index)?;
    let output = entry.output.clone();
    state.entries.push_front(entry);
    Some(output)
}

/// Ищет результат по fingerprint семантики, игнорируя presentation-only изменения.
pub(super) fn cache_get_semantic(semantic_fingerprint: &str) -> Option<PawnGeneratedSource> {
    let mut state = cache_state().lock().ok()?;
    let index = state
        .entries
        .iter()
        .position(|entry| entry.semantic_fingerprint == semantic_fingerprint)?;
    let entry = state.entries.remove(index)?;
    let output = entry.output.clone();
    state.entries.push_front(entry);
    Some(output)
}


/// Возвращает unit по составному ключу и обновляет LRU-позицию.
pub(super) fn cache_get_unit(unit_id: &str, fingerprint: &str) -> Option<PawnGeneratedSource> {
    let mut state = cache_state().lock().ok()?;
    let Some(index) = state.unit_entries.iter().position(|entry| {
        entry.unit_id == unit_id && entry.fingerprint == fingerprint
    }) else {
        state.unit_stats.misses = state.unit_stats.misses.saturating_add(1);
        return None;
    };
    let Some(entry) = state.unit_entries.remove(index) else {
        state.unit_stats.misses = state.unit_stats.misses.saturating_add(1);
        return None;
    };
    let generated = entry.generated.clone();
    state.unit_entries.push_front(entry);
    state.unit_stats.hits = state.unit_stats.hits.saturating_add(1);
    Some(generated)
}

/// Учитывает запись, которая нашлась, но не прошла integrity validation.
pub(super) fn cache_note_invalid_unit() {
    if let Ok(mut state) = cache_state().lock() {
        state.unit_stats.invalid_entries = state.unit_stats.invalid_entries.saturating_add(1);
    }
}

/// Учитывает попадание в persistent cache.
pub(super) fn cache_note_persistent_hit() {
    if let Ok(mut state) = cache_state().lock() {
        state.unit_stats.persistent_hits = state.unit_stats.persistent_hits.saturating_add(1);
    }
}

/// Учитывает отсутствие persistent cache entry.
pub(super) fn cache_note_persistent_miss() {
    if let Ok(mut state) = cache_state().lock() {
        state.unit_stats.persistent_misses = state.unit_stats.persistent_misses.saturating_add(1);
    }
}

/// Учитывает успешную запись на диск.
pub(super) fn cache_note_persistent_write() {
    if let Ok(mut state) = cache_state().lock() {
        state.unit_stats.persistent_writes = state.unit_stats.persistent_writes.saturating_add(1);
    }
}

/// Учитывает повреждённую или несовместимую persistent entry.
pub(super) fn cache_note_persistent_invalid() {
    if let Ok(mut state) = cache_state().lock() {
        state.unit_stats.persistent_invalid_entries = state.unit_stats.persistent_invalid_entries.saturating_add(1);
    }
}

/// Возвращает согласованный snapshot статистики unit cache.
pub(super) fn cache_unit_stats() -> UnitCacheStats {
    let Ok(state) = cache_state().lock() else {
        return UnitCacheStats::default();
    };
    UnitCacheStats {
        entries: state.unit_entries.len(),
        bytes: state.unit_total_bytes,
        ..state.unit_stats
    }
}

/// Сохраняет unit в отдельном LRU с ограничением памяти и числа записей.
pub(super) fn cache_insert_unit(
    unit_id: &str,
    fingerprint: &str,
    generated: PawnGeneratedSource,
) {
    let weight = serde_json::to_vec(&generated)
        .map_or(usize::MAX, |serialized| serialized.len());
    if weight > MAX_UNIT_CACHE_BYTES {
        return;
    }
    let Ok(mut state) = cache_state().lock() else { return; };
    if let Some(index) = state.unit_entries.iter().position(|entry| {
        entry.unit_id == unit_id && entry.fingerprint == fingerprint
    }) {
        if let Some(previous) = state.unit_entries.remove(index) {
            state.unit_total_bytes = state.unit_total_bytes.saturating_sub(previous.weight);
        }
    }
    state.unit_total_bytes = state.unit_total_bytes.saturating_add(weight);
    state.unit_stats.insertions = state.unit_stats.insertions.saturating_add(1);
    state.unit_entries.push_front(UnitCacheEntry {
        unit_id: unit_id.to_string(),
        fingerprint: fingerprint.to_string(),
        generated,
        weight,
    });
    while state.unit_entries.len() > MAX_UNIT_CACHE_ENTRIES
        || state.unit_total_bytes > MAX_UNIT_CACHE_BYTES
    {
        let Some(oldest) = state.unit_entries.pop_back() else { break; };
        state.unit_total_bytes = state.unit_total_bytes.saturating_sub(oldest.weight);
        state.unit_stats.evictions = state.unit_stats.evictions.saturating_add(1);
    }
}


/// Сохраняет небольшой успешный результат в пределах общего memory budget.
pub(super) fn cache_insert(
    input: &str,
    semantic_fingerprint: &str,
    output: PawnGeneratedSource,
) {
    let weight = entry_weight(input, &output);

    // Один крупный проект не должен вытеснять весь полезный кэш.
    if weight > MAX_CACHE_BYTES {
        return;
    }

    let Ok(mut state) = cache_state().lock() else {
        return;
    };

    if let Some(index) = state.entries.iter().position(|entry| entry.input == input) {
        if let Some(previous) = state.entries.remove(index) {
            state.total_bytes = state.total_bytes.saturating_sub(previous.weight);
        }
    }

    state.total_bytes = state.total_bytes.saturating_add(weight);
    state.entries.push_front(CacheEntry {
        input: input.to_string(),
        semantic_fingerprint: semantic_fingerprint.to_string(),
        output,
        weight,
    });

    while state.entries.len() > MAX_CACHE_ENTRIES || state.total_bytes > MAX_CACHE_BYTES {
        let Some(oldest) = state.entries.pop_back() else {
            break;
        };

        state.total_bytes = state.total_bytes.saturating_sub(oldest.weight);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, OnceLock};

    use super::{cache_get, cache_get_semantic, cache_get_unit, cache_insert, cache_insert_unit, cache_state, entry_weight, CacheState};
    use crate::visual::compiler::backend::PawnGeneratedSource;
    use crate::visual::compiler::optimization::OptimizationReport;

    static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    fn generated(code: &str) -> PawnGeneratedSource {
        PawnGeneratedSource {
            source_map_version: 2,
            code: code.to_string(),
            source_map: Vec::new(),
            diagnostics: Vec::new(),
            optimization_report: OptimizationReport::default(),
        }
    }

    fn reset_cache() {
        if let Ok(mut state) = cache_state().lock() {
            *state = CacheState::default();
        }
    }


    #[test]
    fn unit_cache_uses_unit_id_and_fingerprint_as_composite_key() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();
        let output = generated("stock CalculateScore() {}");
        cache_insert_unit("function:a", "fp-1", output.clone());
        assert_eq!(cache_get_unit("function:a", "fp-1"), Some(output));
        assert_eq!(cache_get_unit("function:b", "fp-1"), None);
        assert_eq!(cache_get_unit("function:a", "fp-2"), None);
    }

    #[test]
    fn unit_cache_replaces_matching_key_without_removing_other_units() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();
        cache_insert_unit("function:a", "fp-a", generated("old"));
        cache_insert_unit("function:a", "fp-a", generated("new"));
        cache_insert_unit("function:b", "fp-b", generated("other"));
        assert_eq!(cache_get_unit("function:a", "fp-a"), Some(generated("new")));
        assert_eq!(cache_get_unit("function:b", "fp-b"), Some(generated("other")));
        let state = cache_state().lock().expect("Cache lock");
        assert_eq!(state.unit_entries.iter().filter(|entry|
            entry.unit_id == "function:a" && entry.fingerprint == "fp-a"
        ).count(), 1);
    }


    #[test]
    fn unit_cache_tracks_hits_misses_insertions_and_memory_usage() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();

        assert_eq!(super::cache_get_unit("function:stats", "missing"), None);
        super::cache_insert_unit("function:stats", "fp-stats", generated("main() {}"));
        assert_eq!(
            super::cache_get_unit("function:stats", "fp-stats"),
            Some(generated("main() {}"))
        );

        let stats = super::cache_unit_stats();
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.insertions, 1);
        assert_eq!(stats.evictions, 0);
        assert_eq!(stats.entries, 1);
        assert!(stats.bytes > 0);
    }

    #[test]
    fn cache_returns_only_exact_input_matches() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();

        cache_insert("project-a", "semantic-a", generated("main() {}"));

        assert_eq!(cache_get("project-a"), Some(generated("main() {}")));
        assert_eq!(cache_get("project-b"), None);
        assert_eq!(cache_get("project-a "), None);
    }

    #[test]
    fn cache_replaces_existing_entry_without_duplicate_keys() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();

        cache_insert("project-a", "semantic-a", generated("old"));
        cache_insert("project-a", "semantic-a", generated("new"));

        assert_eq!(cache_get("project-a"), Some(generated("new")));

        let state = cache_state().lock().expect("Кэш не должен быть poisoned");
        assert_eq!(
            state.entries.iter().filter(|entry| entry.input == "project-a").count(),
            1
        );
    }

    #[test]
    fn cache_preserves_source_map_version_and_optimization_decisions() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();

        let mut output = generated("main() {}");
        output.optimization_report.decisions.push(
            super::super::optimization::OptimizationDecision {
                pass: "constant-folding".to_string(),
                action: "folded".to_string(),
                graph_id: "eventGraph".to_string(),
                node_id: "constant_add".to_string(),
                pin_id: Some("result".to_string()),
                reason: "Оба операнда являются константами.".to_string(),
            },
        );

        cache_insert("golden-project", "golden-semantic", output.clone());

        assert_eq!(cache_get("golden-project"), Some(output));
    }

    #[test]
    fn cache_memory_accounting_includes_optimization_trace() {
        let baseline = generated("main() {}");
        let mut traced = generated("main() {}");
        traced.optimization_report.decisions.push(
            super::super::optimization::OptimizationDecision {
                pass: "constant-folding".to_string(),
                action: "folded".to_string(),
                graph_id: "eventGraph".to_string(),
                node_id: "large_trace_node".to_string(),
                pin_id: Some("result".to_string()),
                reason: "Подробное объяснение решения оптимизатора должно учитываться в размере кэша."
                    .to_string(),
            },
        );

        assert!(
            entry_weight("same-input", &traced) > entry_weight("same-input", &baseline),
            "Optimization Report должен учитываться в cache memory budget"
        );
    }

    #[test]
    fn semantic_cache_reuses_output_for_equivalent_compilation_inputs() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();

        let output = generated("public OnGameModeInit() {}");
        cache_insert("layout-a", "fingerprint-stable", output.clone());

        assert_eq!(
            cache_get_semantic("fingerprint-stable"),
            Some(output),
            "Семантически одинаковые проекты должны переиспользовать готовый результат"
        );
        assert_eq!(cache_get_semantic("fingerprint-missing"), None);
    }

    #[test]
    fn cache_hit_refreshes_lru_position() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();

        cache_insert("first", "semantic-first", generated("1"));
        cache_insert("second", "semantic-second", generated("2"));

        assert_eq!(cache_get("first"), Some(generated("1")));

        let state = cache_state().lock().expect("Кэш не должен быть poisoned");
        assert_eq!(state.entries.front().map(|entry| entry.input.as_str()), Some("first"));
    }
    #[test]
    fn unit_cache_enforces_entry_limit_and_evicts_least_recently_used() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();
        for index in 0..=super::MAX_UNIT_CACHE_ENTRIES {
            cache_insert_unit(&format!("function:{index}"), &format!("fp-{index}"), generated("main() {}"));
        }
        let stats = super::cache_unit_stats();
        assert_eq!(stats.entries, super::MAX_UNIT_CACHE_ENTRIES);
        assert_eq!(stats.evictions, 1);
        assert_eq!(cache_get_unit("function:0", "fp-0"), None);
        assert!(cache_get_unit("function:1", "fp-1").is_some());
    }

    #[test]
    fn unit_cache_refreshes_lru_position_before_eviction() {
        let _guard = TEST_LOCK.get_or_init(|| Mutex::new(())).lock().expect("Test lock");
        reset_cache();
        for index in 0..super::MAX_UNIT_CACHE_ENTRIES {
            cache_insert_unit(&format!("function:{index}"), &format!("fp-{index}"), generated("main() {}"));
        }
        assert!(cache_get_unit("function:0", "fp-0").is_some());
        cache_insert_unit("function:new", "fp-new", generated("main() {}"));
        assert!(cache_get_unit("function:0", "fp-0").is_some());
        assert_eq!(cache_get_unit("function:1", "fp-1"), None);
        assert!(cache_get_unit(
            &format!("function:{}", super::MAX_UNIT_CACHE_ENTRIES - 1),
            &format!("fp-{}", super::MAX_UNIT_CACHE_ENTRIES - 1),
        ).is_some());
        assert_eq!(super::cache_unit_stats().evictions, 1);
    }

}
