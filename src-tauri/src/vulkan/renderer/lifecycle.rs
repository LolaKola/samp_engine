//! Lifecycle и диагностика единственного Vulkan Renderer instance.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::deferred::{DeferredRetirementMetrics, DeferredRetirementSnapshot};
use super::queue::{RendererCommandQueueSnapshot, RendererCommandSender};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RendererStatus {
    Starting = 0,
    Running = 1,
    Stopping = 2,
    Stopped = 3,
    Failed = 4,
}

impl RendererStatus {
    fn from_raw(value: u8) -> Self {
        match value {
            1 => Self::Running,
            2 => Self::Stopping,
            3 => Self::Stopped,
            4 => Self::Failed,
            _ => Self::Starting,
        }
    }

    fn is_terminal(self) -> bool {
        matches!(self, Self::Stopped | Self::Failed)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererRuntimeSnapshot {
    pub status: RendererStatus,
    pub started_at_ms: Option<u64>,
    pub stopped_at_ms: Option<u64>,
    pub uptime_ms: Option<u64>,
    pub last_error: Option<String>,
    pub command_queue: RendererCommandQueueSnapshot,
    pub deferred_retirement: DeferredRetirementSnapshot,
}

pub struct RendererLifecycle {
    status: AtomicU8,
    started_at_ms: AtomicU64,
    stopped_at_ms: AtomicU64,
    last_error: Mutex<Option<String>>,
}

impl Default for RendererLifecycle {
    fn default() -> Self {
        Self::new()
    }
}

impl RendererLifecycle {
    pub fn new() -> Self {
        Self {
            status: AtomicU8::new(RendererStatus::Starting as u8),
            started_at_ms: AtomicU64::new(0),
            stopped_at_ms: AtomicU64::new(0),
            last_error: Mutex::new(None),
        }
    }

    /// Переводит Renderer в Running только из Starting.
    pub fn mark_running(&self) {
        if self
            .status
            .compare_exchange(
                RendererStatus::Starting as u8,
                RendererStatus::Running as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            self.started_at_ms.store(now_ms(), Ordering::Release);
        }
    }

    /// Инициирует остановку без перезаписи уже терминального статуса.
    pub fn request_stop(&self) {
        loop {
            let current = self.status.load(Ordering::Acquire);
            let status = RendererStatus::from_raw(current);

            if status.is_terminal() || status == RendererStatus::Stopping {
                return;
            }

            if self
                .status
                .compare_exchange(
                    current,
                    RendererStatus::Stopping as u8,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
            {
                return;
            }
        }
    }

    pub fn mark_stopped(&self) {
        let current = self.status.load(Ordering::Acquire);
        if RendererStatus::from_raw(current) != RendererStatus::Failed {
            self.stopped_at_ms.store(now_ms(), Ordering::Release);
            self.status
                .store(RendererStatus::Stopped as u8, Ordering::Release);
        }
    }

    pub fn mark_failed(&self, error: impl Into<String>) {
        if let Ok(mut last_error) = self.last_error.lock() {
            *last_error = Some(error.into());
        }

        self.stopped_at_ms.store(now_ms(), Ordering::Release);
        self.status
            .store(RendererStatus::Failed as u8, Ordering::Release);
    }

    pub fn snapshot(
        &self,
        commands: &RendererCommandSender,
        deferred_retirement: &DeferredRetirementMetrics,
    ) -> RendererRuntimeSnapshot {
        let status = RendererStatus::from_raw(self.status.load(Ordering::Acquire));
        let started_at = self.started_at_ms.load(Ordering::Acquire);
        let stopped_at = self.stopped_at_ms.load(Ordering::Acquire);
        let started_at_ms = (started_at > 0).then_some(started_at);
        let stopped_at_ms = (stopped_at > 0).then_some(stopped_at);

        let uptime_ms = started_at_ms.map(|started| {
            let end = stopped_at_ms.unwrap_or_else(now_ms);
            end.saturating_sub(started)
        });

        let last_error = self
            .last_error
            .lock()
            .map(|error| error.clone())
            .unwrap_or_else(|_| Some("Renderer lifecycle state poisoned".to_string()));

        RendererRuntimeSnapshot {
            status,
            started_at_ms,
            stopped_at_ms,
            uptime_ms,
            last_error,
            command_queue: commands.snapshot(),
            deferred_retirement: deferred_retirement.snapshot(),
        }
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
    use super::{RendererLifecycle, RendererStatus};
    use crate::vulkan::renderer::deferred::DeferredRetirementMetrics;
    use crate::vulkan::renderer::queue::bounded_command_queue;

    #[test]
    fn lifecycle_starts_in_starting_state() {
        let lifecycle = RendererLifecycle::new();
        let (sender, _receiver) = bounded_command_queue(2);
        let deferred_retirement = DeferredRetirementMetrics::default();

        let snapshot = lifecycle.snapshot(&sender, &deferred_retirement);

        assert_eq!(snapshot.status, RendererStatus::Starting);
        assert!(snapshot.started_at_ms.is_none());
        assert!(snapshot.stopped_at_ms.is_none());
        assert!(snapshot.last_error.is_none());
    }

    #[test]
    fn lifecycle_transitions_to_running_and_stopped() {
        let lifecycle = RendererLifecycle::new();
        let (sender, _receiver) = bounded_command_queue(2);
        let deferred_retirement = DeferredRetirementMetrics::default();

        lifecycle.mark_running();
        assert_eq!(lifecycle.snapshot(&sender, &deferred_retirement).status, RendererStatus::Running);

        lifecycle.request_stop();
        assert_eq!(lifecycle.snapshot(&sender, &deferred_retirement).status, RendererStatus::Stopping);

        lifecycle.mark_stopped();
        let snapshot = lifecycle.snapshot(&sender, &deferred_retirement);

        assert_eq!(snapshot.status, RendererStatus::Stopped);
        assert!(snapshot.started_at_ms.is_some());
        assert!(snapshot.stopped_at_ms.is_some());
    }

    #[test]
    fn failed_state_is_not_overwritten_by_stopped() {
        let lifecycle = RendererLifecycle::new();
        let (sender, _receiver) = bounded_command_queue(2);
        let deferred_retirement = DeferredRetirementMetrics::default();

        lifecycle.mark_failed("test render failure");
        lifecycle.mark_stopped();

        let snapshot = lifecycle.snapshot(&sender, &deferred_retirement);
        assert_eq!(snapshot.status, RendererStatus::Failed);
        assert_eq!(snapshot.last_error.as_deref(), Some("test render failure"));
    }
}
