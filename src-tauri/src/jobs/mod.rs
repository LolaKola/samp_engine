//! Общая система фоновых заданий приложения.
//!
//! Тяжёлая работа выполняется в blocking worker, а её жизненный цикл,
//! прогресс, отмена и результат принадлежат единому JobManager.
//! Vulkan handles намеренно не передаются worker-потокам: GPU-команды
//! остаются на выделенном renderer thread.

use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};

const MAX_ACTIVE_JOBS: usize = 8;
const MAX_RETAINED_FINISHED_JOBS: usize = 64;
const JOB_UPDATED_EVENT: &str = "background-job-updated";

static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);

/// VulkanOperation и ProjectOperation зарезервированы под следующие этапы.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundJobKind {
    AssetCatalogScan,
    PawnWorkspaceIndex,
    PawnCompile,
    VulkanOperation,
    ProjectOperation,
}

/// Renderer scope будет активирован при переходе на Vulkan Render Architecture.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundJobScope {
    Application,
    Project,
    Renderer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundJobStatus {
    Queued,
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}

impl BackgroundJobStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BackgroundJobProgress {
    pub phase: String,
    pub message: Option<String>,
    pub current: Option<u64>,
    pub total: Option<u64>,
    pub percent: Option<u8>,
}

impl BackgroundJobProgress {
    pub fn new(
        phase: impl Into<String>,
        message: Option<String>,
        current: Option<u64>,
        total: Option<u64>,
    ) -> Self {
        let percent = match (current, total) {
            (Some(current), Some(total)) if total > 0 => {
                Some(((current.saturating_mul(100) / total).min(100)) as u8)
            }
            _ => None,
        };

        Self {
            phase: phase.into(),
            message,
            current,
            total,
            percent,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BackgroundJobSnapshot {
    pub id: String,
    pub kind: BackgroundJobKind,
    pub scope: BackgroundJobScope,
    /// ID Project Session, которой принадлежит задание.
    pub project_session_id: Option<String>,
    pub status: BackgroundJobStatus,
    pub created_at_ms: u64,
    pub started_at_ms: Option<u64>,
    pub finished_at_ms: Option<u64>,
    pub progress: BackgroundJobProgress,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub can_cancel: bool,
}

struct JobEntry {
    snapshot: BackgroundJobSnapshot,
    cancellation: Arc<AtomicBool>,
}

#[derive(Default)]
struct JobRegistry {
    entries: HashMap<String, JobEntry>,
    finished_order: VecDeque<String>,
}

#[derive(Clone, Default)]
pub struct JobManager {
    registry: Arc<Mutex<JobRegistry>>,
}

impl JobManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Регистрирует задание и запускает его в blocking worker.
    ///
    /// Результат сериализуется в JSON один раз на границе Rust → Tauri.
    pub fn spawn<F>(
        &self,
        app: AppHandle,
        kind: BackgroundJobKind,
        scope: BackgroundJobScope,
        project_session_id: Option<String>,
        task: F,
    ) -> Result<String, String>
    where
        F: FnOnce(JobContext) -> Result<Value, String> + Send + 'static,
    {
        let id = create_job_id();
        let cancellation = Arc::new(AtomicBool::new(false));

        let snapshot = {
            let mut registry = self
                .registry
                .lock()
                .map_err(|error| error.to_string())?;

            let active_count = registry
                .entries
                .values()
                .filter(|entry| !entry.snapshot.status.is_finished())
                .count();

            if active_count >= MAX_ACTIVE_JOBS {
                return Err(format!(
                    "Достигнут лимит фоновых заданий ({MAX_ACTIVE_JOBS}). Дождись завершения текущих операций или отмени лишние."
                ));
            }

            let snapshot = BackgroundJobSnapshot {
                id: id.clone(),
                kind,
                scope,
                project_session_id,
                status: BackgroundJobStatus::Queued,
                created_at_ms: now_ms(),
                started_at_ms: None,
                finished_at_ms: None,
                progress: BackgroundJobProgress {
                    phase: "queued".to_string(),
                    message: Some("Задание добавлено в очередь".to_string()),
                    ..BackgroundJobProgress::default()
                },
                result: None,
                error: None,
                can_cancel: true,
            };

            registry.entries.insert(
                id.clone(),
                JobEntry {
                    snapshot: snapshot.clone(),
                    cancellation: Arc::clone(&cancellation),
                },
            );

            snapshot
        };

        emit_job(&app, &snapshot);

        let manager = self.clone();
        let worker_app = app.clone();
        let worker_id = id.clone();

        // Tauri blocking pool изолирует файловую индексацию и pawncc
        // от async command runtime и WebView IPC.
        let _worker = tauri::async_runtime::spawn_blocking(move || {
            let context = JobContext {
                id: worker_id.clone(),
                manager: manager.clone(),
                app: worker_app.clone(),
                cancellation,
            };

            if !manager.mark_running(&worker_app, &worker_id) {
                return;
            }

            let outcome = catch_unwind(AssertUnwindSafe(|| task(context.clone())));

            let result = match outcome {
                Ok(result) => result,
                Err(payload) => {
                    let message = payload
                        .downcast_ref::<&str>()
                        .map(|value| (*value).to_string())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "Фоновое задание завершилось panic".to_string());

                    Err(message)
                }
            };

            manager.finish(&worker_app, &worker_id, result);
        });

        Ok(id)
    }

    pub fn get(&self, id: &str) -> Result<BackgroundJobSnapshot, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|error| error.to_string())?;

        registry
            .entries
            .get(id)
            .map(|entry| entry.snapshot.clone())
            .ok_or_else(|| format!("Фоновое задание не найдено: {id}"))
    }

    pub fn list(&self) -> Result<Vec<BackgroundJobSnapshot>, String> {
        let registry = self
            .registry
            .lock()
            .map_err(|error| error.to_string())?;

        let mut jobs = registry
            .entries
            .values()
.map(|entry| snapshot_without_result(&entry.snapshot))
            .collect::<Vec<_>>();

        jobs.sort_by(|left, right| right.created_at_ms.cmp(&left.created_at_ms));

        Ok(jobs)
    }

    /// Возвращает и освобождает уже полученный результат задания.
    pub fn acknowledge_result(
        &self,
        app: &AppHandle,
        id: &str,
    ) -> Result<BackgroundJobSnapshot, String> {
        let snapshot = {
            let mut registry = self
                .registry
                .lock()
                .map_err(|error| error.to_string())?;

            let entry = registry
                .entries
                .get_mut(id)
                .ok_or_else(|| format!("Фоновое задание не найдено: {id}"))?;

            if !entry.snapshot.status.is_finished() {
                return Err("Результат фонового задания ещё не готов".to_string());
            }

            // Снимок для текущего IPC-ответа уже не содержит payload.
            entry.snapshot.result = None;
            entry.snapshot.clone()
        };

        emit_job(app, &snapshot);

        Ok(snapshot)
    }

    /// Запрашивает отмену одного задания.
    ///
    /// Задание считается отменённым только после фактического завершения worker.
    pub fn cancel(&self, app: &AppHandle, id: &str) -> Result<bool, String> {
        let snapshot = {
            let mut registry = self
                .registry
                .lock()
                .map_err(|error| error.to_string())?;

            let Some(entry) = registry.entries.get_mut(id) else {
                return Err(format!("Фоновое задание не найдено: {id}"));
            };

            if entry.snapshot.status.is_finished()
                || entry.snapshot.status == BackgroundJobStatus::Cancelling
            {
                return Ok(false);
            }

            entry.cancellation.store(true, Ordering::Release);
            entry.snapshot.status = BackgroundJobStatus::Cancelling;
            entry.snapshot.progress.phase = "cancelling".to_string();
            entry.snapshot.progress.message =
                Some("Ожидание безопасной остановки задания".to_string());
            entry.snapshot.can_cancel = false;

            entry.snapshot.clone()
        };

        emit_job(app, &snapshot);

        Ok(true)
    }

    /// Отменяет задания выбранного владельца перед закрытием ресурса.
    pub fn cancel_scope(&self, app: &AppHandle, scope: BackgroundJobScope) -> Result<usize, String> {
        let snapshots = {
            let mut registry = self
                .registry
                .lock()
                .map_err(|error| error.to_string())?;

            let mut changed = Vec::new();

            for entry in registry.entries.values_mut() {
                if entry.snapshot.scope != scope
                    || entry.snapshot.status.is_finished()
                    || entry.snapshot.status == BackgroundJobStatus::Cancelling
                {
                    continue;
                }

                entry.cancellation.store(true, Ordering::Release);
                entry.snapshot.status = BackgroundJobStatus::Cancelling;
                entry.snapshot.progress.phase = "cancelling".to_string();
                entry.snapshot.progress.message =
                    Some("Ресурс закрывается, задание останавливается".to_string());
                entry.snapshot.can_cancel = false;

                changed.push(entry.snapshot.clone());
            }

            changed
        };

        let count = snapshots.len();

        for snapshot in snapshots {
            emit_job(app, &snapshot);
        }

        Ok(count)
    }

    /// Отменяет задания всех областей и ожидает завершения worker-ов.
    ///
    /// Приложение не должно уничтожать renderer/project resources, пока
    /// worker ещё использует их. Timeout приводит к отказу от shutdown:
    /// закрытие окна остаётся заблокированным, ресурсы не освобождаются.
    pub fn cancel_all_and_wait(
        &self,
        app: &AppHandle,
        timeout: Duration,
    ) -> Result<(), String> {
        for scope in [
            BackgroundJobScope::Project,
            BackgroundJobScope::Application,
            BackgroundJobScope::Renderer,
        ] {
            self.cancel_scope(app, scope)?;
        }

        let started = Instant::now();

        loop {
            let active_count = {
                let registry = self
                    .registry
                    .lock()
                    .map_err(|error| error.to_string())?;

                registry
                    .entries
                    .values()
                    .filter(|entry| !entry.snapshot.status.is_finished())
                    .count()
            };

            if active_count == 0 {
                return Ok(());
            }

            if started.elapsed() >= timeout {
                return Err(format!(
                    "Не удалось безопасно завершить приложение:                      {active_count} фоновых заданий ещё выполняются"
                ));
            }

            std::thread::sleep(Duration::from_millis(25));
        }
    }

    pub fn clear_finished(&self) -> Result<usize, String> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|error| error.to_string())?;

        let before = registry.entries.len();

        registry
            .entries
            .retain(|_, entry| !entry.snapshot.status.is_finished());

        registry.finished_order.clear();

        Ok(before - registry.entries.len())
    }

    fn mark_running(&self, app: &AppHandle, id: &str) -> bool {
        let snapshot = {
            let mut registry = match self.registry.lock() {
                Ok(registry) => registry,
                Err(_) => return false,
            };

            let Some(entry) = registry.entries.get_mut(id) else {
                return false;
            };

            if entry.cancellation.load(Ordering::Acquire) {
                entry.snapshot.status = BackgroundJobStatus::Cancelled;
                entry.snapshot.finished_at_ms = Some(now_ms());
                entry.snapshot.progress.phase = "cancelled".to_string();
                entry.snapshot.progress.message = Some("Задание отменено до запуска".to_string());
                entry.snapshot.can_cancel = false;

                let snapshot = entry.snapshot.clone();
                registry.finished_order.push_back(id.to_string());
                prune_finished(&mut registry);

                snapshot
            } else {
                entry.snapshot.status = BackgroundJobStatus::Running;
                entry.snapshot.started_at_ms = Some(now_ms());
                entry.snapshot.progress.phase = "starting".to_string();
                entry.snapshot.progress.message = Some("Фоновый worker запущен".to_string());
                entry.snapshot.clone()
            }
        };

        let running = snapshot.status == BackgroundJobStatus::Running;
        emit_job(app, &snapshot);

        running
    }

    fn update_progress(
        &self,
        app: &AppHandle,
        id: &str,
        progress: BackgroundJobProgress,
    ) {
        let snapshot = {
            let mut registry = match self.registry.lock() {
                Ok(registry) => registry,
                Err(_) => return,
            };

            let Some(entry) = registry.entries.get_mut(id) else {
                return;
            };

            if entry.snapshot.status.is_finished() {
                return;
            }

            entry.snapshot.progress = progress;
            entry.snapshot.clone()
        };

        emit_job(app, &snapshot);
    }

    fn finish(&self, app: &AppHandle, id: &str, result: Result<Value, String>) {
        let snapshot = {
            let mut registry = match self.registry.lock() {
                Ok(registry) => registry,
                Err(_) => return,
            };

            let Some(entry) = registry.entries.get_mut(id) else {
                return;
            };

            if entry.cancellation.load(Ordering::Acquire) {
                entry.snapshot.status = BackgroundJobStatus::Cancelled;
                entry.snapshot.error = None;
                entry.snapshot.result = None;
                entry.snapshot.progress.phase = "cancelled".to_string();
                entry.snapshot.progress.message = Some("Задание отменено".to_string());
            } else {
                match result {
                    Ok(value) => {
                        entry.snapshot.status = BackgroundJobStatus::Succeeded;
                        entry.snapshot.result = Some(value);
                        entry.snapshot.error = None;
                        entry.snapshot.progress.phase = "completed".to_string();
                        entry.snapshot.progress.message = Some("Задание завершено".to_string());
                        entry.snapshot.progress.current = Some(1);
                        entry.snapshot.progress.total = Some(1);
                        entry.snapshot.progress.percent = Some(100);
                    }
                    Err(error) => {
                        entry.snapshot.status = BackgroundJobStatus::Failed;
                        entry.snapshot.error = Some(error);
                        entry.snapshot.progress.phase = "failed".to_string();
                        entry.snapshot.progress.message =
                            Some("Задание завершилось с ошибкой".to_string());
                    }
                }
            }

            entry.snapshot.finished_at_ms = Some(now_ms());
            entry.snapshot.can_cancel = false;

            let snapshot = snapshot_without_result(&entry.snapshot);
            registry.finished_order.push_back(id.to_string());
            prune_finished(&mut registry);

            snapshot
        };

        emit_job(app, &snapshot);
    }
}

#[derive(Clone)]
pub struct JobContext {
    id: String,
    manager: JobManager,
    app: AppHandle,
    cancellation: Arc<AtomicBool>,
}

impl JobContext {
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.load(Ordering::Acquire)
    }

    pub fn checkpoint(&self) -> Result<(), String> {
        if self.is_cancelled() {
            Err("Фоновое задание отменено".to_string())
        } else {
            Ok(())
        }
    }

    pub fn report_progress(
        &self,
        phase: impl Into<String>,
        message: impl Into<String>,
        current: Option<u64>,
        total: Option<u64>,
    ) {
        self.manager.update_progress(
            &self.app,
            &self.id,
            BackgroundJobProgress::new(
                phase,
                Some(message.into()),
                current,
                total,
            ),
        );
    }
}

fn create_job_id() -> String {
    format!(
        "job-{}-{}",
        now_ms(),
        NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed)
    )
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

fn emit_job(app: &AppHandle, snapshot: &BackgroundJobSnapshot) {
    // Event содержит только metadata и не клонирует крупный Asset Catalog.
    let event_snapshot = snapshot_without_result(snapshot);

    // Ошибка доставки UI-события не должна ломать сам worker.
    let _ = app.emit(JOB_UPDATED_EVENT, &event_snapshot);
}

/// Создаёт компактный снимок состояния без сериализуемого payload.
fn snapshot_without_result(snapshot: &BackgroundJobSnapshot) -> BackgroundJobSnapshot {
    BackgroundJobSnapshot {
        id: snapshot.id.clone(),
        kind: snapshot.kind,
        scope: snapshot.scope,
        project_session_id: snapshot.project_session_id.clone(),
        status: snapshot.status,
        created_at_ms: snapshot.created_at_ms,
        started_at_ms: snapshot.started_at_ms,
        finished_at_ms: snapshot.finished_at_ms,
        progress: snapshot.progress.clone(),
        result: None,
        error: snapshot.error.clone(),
        can_cancel: snapshot.can_cancel,
    }
}

fn prune_finished(registry: &mut JobRegistry) {
    while registry.finished_order.len() > MAX_RETAINED_FINISHED_JOBS {
        let Some(oldest_id) = registry.finished_order.pop_front() else {
            break;
        };

        if registry
            .entries
            .get(&oldest_id)
            .is_some_and(|entry| entry.snapshot.status.is_finished())
        {
            registry.entries.remove(&oldest_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BackgroundJobProgress, BackgroundJobStatus};

    #[test]
    fn progress_percent_is_bounded_and_handles_unknown_total() {
        assert_eq!(
            BackgroundJobProgress::new("scan", None, Some(1), Some(4)).percent,
            Some(25)
        );
        assert_eq!(
            BackgroundJobProgress::new("scan", None, Some(9), Some(4)).percent,
            Some(100)
        );
        assert_eq!(
            BackgroundJobProgress::new("scan", None, Some(1), None).percent,
            None
        );
        assert_eq!(
            BackgroundJobProgress::new("scan", None, Some(1), Some(0)).percent,
            None
        );
    }

    #[test]
    fn only_terminal_states_are_finished() {
        assert!(!BackgroundJobStatus::Queued.is_finished());
        assert!(!BackgroundJobStatus::Running.is_finished());
        assert!(!BackgroundJobStatus::Cancelling.is_finished());
        assert!(BackgroundJobStatus::Succeeded.is_finished());
        assert!(BackgroundJobStatus::Failed.is_finished());
        assert!(BackgroundJobStatus::Cancelled.is_finished());
    }
}
