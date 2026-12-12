use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Emitter};

use crate::pawn::workspace::{PawnProjectIndexReport, PawnProjectIndexer, PawnProjectWatcher};

use crate::vulkan::renderer::VkHandle;

/// Глобальное состояние приложения.
pub struct AppState {
    pub renderer: Mutex<Option<VkHandle>>,

    project_root: Mutex<Option<PathBuf>>,

    pub(crate) project_lifecycle: Mutex<()>,

    /// Индексатор текущего Pawn Workspace.
    pawn_workspace: Mutex<Option<Arc<Mutex<PawnProjectIndexer>>>>,

    /// Фоновый watcher текущего проекта.
    pawn_watcher: Mutex<Option<PawnProjectWatcher>>,
}

impl AppState {
    pub(crate) fn new() -> Self {
        Self {
            renderer: Mutex::new(None),
            project_root: Mutex::new(None),
            project_lifecycle: Mutex::new(()),
            pawn_workspace: Mutex::new(None),
            pawn_watcher: Mutex::new(None),
        }
    }

    /// Устанавливает активный проект.
    ///
    /// Сохраняет только канонический путь существующей директории.
    pub(crate) fn set_active_project_root(&self, root: &str) -> Result<(), String> {
        let canonical = PathBuf::from(root)
            .canonicalize()
            .map_err(|error| format!("Не удалось определить папку проекта: {error}"))?;

        if !canonical.is_dir() {
            return Err("Корень проекта не является папкой".into());
        }

        let mut active = self
            .project_root
            .lock()
            .map_err(|error| error.to_string())?;

        *active = Some(canonical);

        Ok(())
    }

    /// Проверяет, что команда обращается именно к активному проекту.
    pub(crate) fn require_active_project_root(
        &self,
        requested_root: &str,
    ) -> Result<PathBuf, String> {
        let requested = PathBuf::from(requested_root)
            .canonicalize()
            .map_err(|error| format!("Некорректный путь проекта: {error}"))?;

        let active = self
            .project_root
            .lock()
            .map_err(|error| error.to_string())?;

        let active = active
            .as_ref()
            .ok_or_else(|| "Сначала открой проект".to_string())?;

        if requested != *active {
            return Err("Доступ к другому проекту запрещён".into());
        }

        Ok(active.clone())
    }

    /// Инициализирует Pawn Workspace для нового активного проекта.
    ///
    /// Первичная индексация выполняется до запуска watcher.
    pub(crate) fn initialize_pawn_workspace(
        &self,
        root: &str,
        include_dirs: Vec<PathBuf>,
        app: AppHandle,
    ) -> Result<PawnProjectIndexReport, String> {
        self.clear_pawn_workspace()?;

        let mut indexer = PawnProjectIndexer::with_include_dirs(root, include_dirs)?;

        let initial_report = indexer.index_project()?;

        let shared_indexer = Arc::new(Mutex::new(indexer));

        {
            let mut slot = self
                .pawn_workspace
                .lock()
                .map_err(|error| error.to_string())?;

            *slot = Some(Arc::clone(&shared_indexer));
        }

        let watcher = PawnProjectWatcher::start(
            shared_indexer,
            Duration::from_millis(1500),
            move |report| {
                // Ошибка доставки события не должна останавливать watcher.
                let _ = app.emit("pawn-workspace-updated", &report);
            },
        )?;

        {
            let mut slot = self
                .pawn_watcher
                .lock()
                .map_err(|error| error.to_string())?;

            *slot = Some(watcher);
        }

        Ok(initial_report)
    }

    /// Возвращает общий индексатор активного проекта.
    pub(crate) fn pawn_workspace_indexer(&self) -> Result<Arc<Mutex<PawnProjectIndexer>>, String> {
        self.pawn_workspace
            .lock()
            .map_err(|error| error.to_string())?
            .as_ref()
            .cloned()
            .ok_or_else(|| "Pawn Workspace не инициализирован".to_string())
    }

    /// Останавливает watcher и освобождает индексатор.
    pub(crate) fn clear_pawn_workspace(&self) -> Result<(), String> {
        let watcher = {
            let mut slot = self
                .pawn_watcher
                .lock()
                .map_err(|error| error.to_string())?;

            slot.take()
        };

        // Останавливаем worker за пределами Mutex.
        if let Some(mut watcher) = watcher {
            watcher.stop();
        }

        let mut workspace = self
            .pawn_workspace
            .lock()
            .map_err(|error| error.to_string())?;

        *workspace = None;

        Ok(())
    }

    /// Закрывает активный проект.
    pub(crate) fn clear_active_project_root(&self) -> Result<(), String> {
        self.clear_pawn_workspace()?;

        let mut active = self
            .project_root
            .lock()
            .map_err(|error| error.to_string())?;

        *active = None;

        Ok(())
    }

    /// Возвращает корень активного проекта.
    pub(crate) fn active_project_root(&self) -> Result<Option<PathBuf>, String> {
        let active = self
            .project_root
            .lock()
            .map_err(|error| error.to_string())?;

        Ok(active.clone())
    }
}
