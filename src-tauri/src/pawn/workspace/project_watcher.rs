//! Pawn Workspace File Watcher.
//!
//! Кроссплатформенное наблюдение за проектом через polling.
//!
//! Не требует notify или платформенных API.
//! Сравнение изменений выполняет PawnProjectIndexer.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::project_indexer::{PawnProjectIndexReport, PawnProjectIndexer};

/// Фоновый watcher Pawn Workspace.
pub struct PawnProjectWatcher {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl PawnProjectWatcher {
    /// Запускает автоматическую проверку проекта.
    ///
    /// `interval` автоматически ограничивается диапазоном 500 мс — 30 сек.
    ///
    /// Callback вызывается только при наличии изменений или issues.
    pub fn start<F>(
        indexer: Arc<Mutex<PawnProjectIndexer>>,
        interval: Duration,
        on_update: F,
    ) -> Result<Self, String>
    where
        F: Fn(PawnProjectIndexReport) + Send + 'static,
    {
        let interval = interval
            .max(Duration::from_millis(500))
            .min(Duration::from_secs(30));

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);

        let worker = thread::Builder::new()
            .name("pawn-workspace-watcher".into())
            .spawn(move || {
                while !thread_stop.load(Ordering::Acquire) {
                    // Разбиваем ожидание на короткие интервалы,
                    // чтобы stop() не ждал окончания полного периода.
                    let mut waited = Duration::ZERO;

                    while waited < interval {
                        if thread_stop.load(Ordering::Acquire) {
                            return;
                        }

                        let slice = Duration::from_millis(100);
                        thread::sleep(slice);
                        waited += slice;
                    }

                    if thread_stop.load(Ordering::Acquire) {
                        break;
                    }

                    let report = {
                        let mut indexer = match indexer.lock() {
                            Ok(indexer) => indexer,
                            Err(_) => break,
                        };

                        indexer.index_project()
                    };

                    match report {
                        Ok(report) if report.has_changes() || !report.issues.is_empty() => {
                            on_update(report);
                        }

                        Ok(_) => {}

                        Err(error) => {
                            on_update(PawnProjectIndexReport {
                                failed_files: 1,
                                issues: vec![error],
                                ..PawnProjectIndexReport::default()
                            });
                        }
                    }
                }
            })
            .map_err(|error| format!("Не удалось запустить Pawn Workspace Watcher: {error}"))?;

        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }

    /// Останавливает watcher и ожидает завершения worker thread.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);

        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.worker.is_some() && !self.stop.load(Ordering::Acquire)
    }
}

impl Drop for PawnProjectWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::PawnProjectWatcher;

    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };

    use std::time::Duration;

    use crate::pawn::workspace::PawnProjectIndexer;

    #[test]
    fn watcher_stops_cleanly() {
        let root =
            std::env::temp_dir().join(format!("samp_engine_watcher_test_{}", std::process::id()));

        std::fs::create_dir_all(&root).unwrap();

        let indexer = PawnProjectIndexer::new(&root).unwrap();
        let shared = Arc::new(Mutex::new(indexer));
        let updated = Arc::new(AtomicBool::new(false));

        let updated_callback = Arc::clone(&updated);

        let mut watcher = PawnProjectWatcher::start(shared, Duration::from_secs(30), move |_| {
            updated_callback.store(true, Ordering::Release);
        })
        .unwrap();

        assert!(watcher.is_running());

        watcher.stop();

        assert!(!watcher.is_running());

        // Сам факт остановки не должен требовать callback.
        assert!(!updated.load(Ordering::Acquire));

        std::fs::remove_dir_all(root).unwrap();
    }
}
