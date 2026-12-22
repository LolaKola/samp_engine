use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Emitter};

use super::project_session::{ProjectSessionManager, ProjectSessionSnapshot};
use crate::jobs::JobManager;
use crate::pawn::debugger::{DebuggerManager, RuntimeAdapterManager};
use crate::pawn::workspace::{PawnProjectIndexReport, PawnProjectIndexer, PawnProjectWatcher};

use crate::vulkan::renderer::VkHandle;

/// Глобальное состояние приложения.
pub struct AppState {
    /// Общий реестр задач, прогресса и отмены.
    pub(crate) jobs: JobManager,

    /// Общий реестр Pawn Debug Sessions.
    pub(crate) pawn_debugger: Mutex<DebuggerManager>,

    /// Runtime adapters с отдельным владением для каждой Debug Session.
    pub(crate) pawn_runtime_adapters: Mutex<RuntimeAdapterManager>,

    pub renderer: Mutex<Option<VkHandle>>,

    /// Авторитетный владелец root и идентичности активной Project Session.
    project_session: ProjectSessionManager,

    pub(crate) project_lifecycle: Mutex<()>,

    // Защита двухфазного завершения приложения.
    shutdown_request_pending: AtomicBool,
    shutdown_authorized: AtomicBool,

    /// Индексатор текущего Pawn Workspace.
    pawn_workspace: Mutex<Option<Arc<Mutex<PawnProjectIndexer>>>>,

    /// Фоновый watcher текущего проекта.
    pawn_watcher: Mutex<Option<PawnProjectWatcher>>,
}

impl AppState {
    pub(crate) fn new() -> Self {
        Self {
            jobs: JobManager::new(),
            pawn_debugger: Mutex::new(DebuggerManager::default()),
            pawn_runtime_adapters: Mutex::new(RuntimeAdapterManager::default()),
            renderer: Mutex::new(None),
            project_session: ProjectSessionManager::new(),
            project_lifecycle: Mutex::new(()),
            shutdown_request_pending: AtomicBool::new(false),
            shutdown_authorized: AtomicBool::new(false),
            pawn_workspace: Mutex::new(None),
            pawn_watcher: Mutex::new(None),
        }
    }

    // ========================================================================
    // APPLICATION SHUTDOWN LIFECYCLE
    // ========================================================================

    /// Регистрирует запрос на закрытие приложения.
    ///
    /// Возвращает true только для первого запроса.
    /// Повторные CloseRequested / ExitRequested не создают
    /// дублирующие события во Frontend.
    pub(crate) fn begin_shutdown_request(&self) -> bool {
        self.shutdown_request_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Проверяет, ожидает ли приложение подтверждения Frontend.
    pub(crate) fn shutdown_request_pending(&self) -> bool {
        self.shutdown_request_pending.load(Ordering::Acquire)
    }

    /// Проверяет, разрешено ли закрытие окна.
    pub(crate) fn shutdown_authorized(&self) -> bool {
        self.shutdown_authorized.load(Ordering::Acquire)
    }

    /// Разрешает закрытие после успешного сохранения и остановки ресурсов.
    pub(crate) fn authorize_shutdown(&self) -> Result<(), String> {
        if !self.shutdown_request_pending() {
            return Err("Нет активного запроса на завершение приложения".into());
        }

        self.shutdown_authorized.store(true, Ordering::Release);

        Ok(())
    }

    /// Отменяет текущий запрос или разрешение на завершение.
    ///
    /// Вызывается, если пользовательские данные не удалось сохранить
    /// или системные ресурсы не удалось корректно остановить.
    pub(crate) fn cancel_shutdown_request(&self) {
        self.shutdown_authorized.store(false, Ordering::Release);
        self.shutdown_request_pending
            .store(false, Ordering::Release);
    }

    /// Устанавливает активный проект.
    ///
    /// Сохраняет только канонический путь существующей директории.
    pub(crate) fn set_active_project_root(&self, root: &str) -> Result<(), String> {
        self.project_session.activate(root).map(|_| ())
    }

    /// Возвращает snapshot сессии проекта, включая fencing token.
    pub(crate) fn project_session_snapshot(&self) -> Result<ProjectSessionSnapshot, String> {
        self.project_session.snapshot()
    }

    /// Проверяет, что async-результат принадлежит актуальной сессии.
    pub(crate) fn require_project_session(
        &self,
        session_id: &str,
    ) -> Result<ProjectSessionSnapshot, String> {
        self.project_session.require_session(session_id)
    }

    /// Проверяет, что команда обращается именно к активному проекту.
    pub(crate) fn require_active_project_root(
        &self,
        requested_root: &str,
    ) -> Result<PathBuf, String> {
        let requested = PathBuf::from(requested_root)
            .canonicalize()
            .map_err(|error| format!("Некорректный путь проекта: {error}"))?;

        let active = self.project_session.require_active_root()?;

        if requested != active {
            return Err("Доступ к другому проекту запрещён".into());
        }

        Ok(active)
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

        self.project_session.close().map(|_| ())
    }

    /// Возвращает корень активного проекта.
    pub(crate) fn active_project_root(&self) -> Result<Option<PathBuf>, String> {
        self.project_session.active_root()
    }
}
