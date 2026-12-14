//! Авторитетная модель активной Project Session.
//!
//! Единственный владелец канонического root, session ID и generation.
//! Frontend и фоновые задачи используют snapshot как fencing token:
//! ответ старой сессии не должен применяться к новой сессии того же проекта.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSessionPhase {
    Closed,
    Active,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSessionSnapshot {
    /// Уникальный идентификатор текущего открытия проекта.
    pub id: Option<String>,

    /// Монотонная ревизия жизненного цикла в пределах процесса.
    pub generation: u64,

    /// Состояние сессии.
    pub phase: ProjectSessionPhase,

    /// Канонический root активного проекта.
    pub root: Option<String>,

    /// Время успешной активации проекта в Unix milliseconds.
    pub opened_at_ms: Option<u64>,
}

impl Default for ProjectSessionSnapshot {
    fn default() -> Self {
        Self {
            id: None,
            generation: 0,
            phase: ProjectSessionPhase::Closed,
            root: None,
            opened_at_ms: None,
        }
    }
}

#[derive(Debug, Default)]
struct ProjectSessionState {
    snapshot: ProjectSessionSnapshot,
    canonical_root: Option<PathBuf>,
}

/// Thread-safe владелец одной активной Project Session.
#[derive(Debug, Default)]
pub struct ProjectSessionManager {
    state: Mutex<ProjectSessionState>,
}

impl ProjectSessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Активирует проект и выдаёт новый fencing token.
    ///
    /// Повторное открытие того же root создаёт новую generation:
    /// старые async-ответы и задачи не считаются частью новой сессии.
    pub fn activate(&self, requested_root: &str) -> Result<ProjectSessionSnapshot, String> {
        let canonical_root = PathBuf::from(requested_root)
            .canonicalize()
            .map_err(|error| format!("Не удалось определить папку проекта: {error}"))?;

        if !canonical_root.is_dir() {
            return Err("Корень проекта не является папкой".to_string());
        }

        let root = canonical_root.to_string_lossy().into_owned();
        let opened_at_ms = now_ms();

        let mut state = self.state.lock().map_err(|error| error.to_string())?;

        let generation = state
            .snapshot
            .generation
            .checked_add(1)
            .ok_or_else(|| "Исчерпан счётчик Project Session generation".to_string())?;

        let snapshot = ProjectSessionSnapshot {
            id: Some(format!("project-session-{generation}-{opened_at_ms}")),
            generation,
            phase: ProjectSessionPhase::Active,
            root: Some(root),
            opened_at_ms: Some(opened_at_ms),
        };

        state.canonical_root = Some(canonical_root);
        state.snapshot = snapshot.clone();

        Ok(snapshot)
    }

    /// Закрывает текущую сессию и инвалидирует её fencing token.
    pub fn close(&self) -> Result<ProjectSessionSnapshot, String> {
        let mut state = self.state.lock().map_err(|error| error.to_string())?;

        if state.snapshot.phase == ProjectSessionPhase::Closed {
            return Ok(state.snapshot.clone());
        }

        let generation = state
            .snapshot
            .generation
            .checked_add(1)
            .ok_or_else(|| "Исчерпан счётчик Project Session generation".to_string())?;

        state.canonical_root = None;
        state.snapshot = ProjectSessionSnapshot {
            id: None,
            generation,
            phase: ProjectSessionPhase::Closed,
            root: None,
            opened_at_ms: None,
        };

        Ok(state.snapshot.clone())
    }

    /// Возвращает неизменяемый snapshot текущей сессии.
    pub fn snapshot(&self) -> Result<ProjectSessionSnapshot, String> {
        let state = self.state.lock().map_err(|error| error.to_string())?;

        Ok(state.snapshot.clone())
    }

    /// Возвращает canonical root только для активной сессии.
    pub fn active_root(&self) -> Result<Option<PathBuf>, String> {
        let state = self.state.lock().map_err(|error| error.to_string())?;

        if state.snapshot.phase != ProjectSessionPhase::Active {
            return Ok(None);
        }

        Ok(state.canonical_root.clone())
    }

    /// Проверяет root и возвращает его канонический путь.
    pub fn require_active_root(&self) -> Result<PathBuf, String> {
        self.active_root()?
            .ok_or_else(|| "Сначала открой проект".to_string())
    }

    /// Проверяет fencing token перед применением асинхронного результата.
    pub fn require_session(&self, session_id: &str) -> Result<ProjectSessionSnapshot, String> {
        let snapshot = self.snapshot()?;

        if snapshot.phase != ProjectSessionPhase::Active
            || snapshot.id.as_deref() != Some(session_id)
        {
            return Err("Результат относится к предыдущей Project Session".to_string());
        }

        Ok(snapshot)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{ProjectSessionManager, ProjectSessionPhase};

    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn create() -> Self {
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default();

            let path = std::env::temp_dir().join(format!(
                "samp_engine_project_session_{}_{}",
                std::process::id(),
                timestamp
            ));

            std::fs::create_dir_all(&path)
                .expect("Временная директория Project Session должна создаваться");

            Self(path)
        }

        fn path(&self) -> &PathBuf {
            &self.0
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_manager_starts_without_active_project() {
        let manager = ProjectSessionManager::new();
        let snapshot = manager.snapshot().expect("Snapshot должен читаться");

        assert_eq!(snapshot.phase, ProjectSessionPhase::Closed);
        assert!(snapshot.id.is_none());
        assert!(snapshot.root.is_none());
        assert_eq!(snapshot.generation, 0);
        assert!(manager
            .active_root()
            .expect("Root должен читаться")
            .is_none());
    }

    #[test]
    fn activation_creates_canonical_session_and_fencing_token() {
        let directory = TempDirectory::create();
        let manager = ProjectSessionManager::new();

        let snapshot = manager
            .activate(&directory.path().to_string_lossy())
            .expect("Сессия должна активироваться");

        let canonical = directory
            .path()
            .canonicalize()
            .expect("Временный root должен канонизироваться");
        let canonical_root = canonical.to_string_lossy().into_owned();

        assert_eq!(snapshot.phase, ProjectSessionPhase::Active);
        assert_eq!(snapshot.root.as_deref(), Some(canonical_root.as_str()));
        assert!(snapshot.id.is_some());
        assert_eq!(snapshot.generation, 1);
        assert_eq!(
            manager.active_root().expect("Root должен читаться"),
            Some(canonical)
        );
    }

    #[test]
    fn reopening_same_root_creates_new_generation_and_invalidates_old_token() {
        let directory = TempDirectory::create();
        let manager = ProjectSessionManager::new();
        let root = directory.path().to_string_lossy().into_owned();

        let first = manager
            .activate(&root)
            .expect("Первое открытие должно пройти");
        let second = manager
            .activate(&root)
            .expect("Повторное открытие должно пройти");

        assert_eq!(second.generation, first.generation + 1);
        assert_ne!(second.id, first.id);
        assert!(manager
            .require_session(first.id.as_deref().unwrap_or_default())
            .is_err());
        assert!(manager
            .require_session(second.id.as_deref().unwrap_or_default())
            .is_ok());
    }

    #[test]
    fn close_invalidates_session_and_advances_generation() {
        let directory = TempDirectory::create();
        let manager = ProjectSessionManager::new();
        let opened = manager
            .activate(&directory.path().to_string_lossy())
            .expect("Сессия должна активироваться");

        let closed = manager.close().expect("Сессия должна закрываться");

        assert_eq!(closed.phase, ProjectSessionPhase::Closed);
        assert_eq!(closed.generation, opened.generation + 1);
        assert!(closed.id.is_none());
        assert!(closed.root.is_none());
        assert!(manager
            .active_root()
            .expect("Root должен читаться")
            .is_none());
        assert!(manager
            .require_session(opened.id.as_deref().unwrap_or_default())
            .is_err());
    }

    #[test]
    fn closing_an_already_closed_session_is_idempotent() {
        let manager = ProjectSessionManager::new();

        let first = manager.close().expect("Закрытая сессия остаётся закрытой");
        let second = manager.close().expect("Повторное закрытие безопасно");

        assert_eq!(first, second);
    }

    #[test]
    fn rejects_file_as_project_root() {
        let file = std::env::current_exe().expect("Тестовый executable должен существовать");
        let manager = ProjectSessionManager::new();

        assert!(manager.activate(&file.to_string_lossy()).is_err());
    }
}
