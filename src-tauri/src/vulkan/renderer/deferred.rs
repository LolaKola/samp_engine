//! Frame-fence driven retirement for GPU-backed scene resources.
//!
//! All queue operations are performed on the Vulkan render thread. A retirement
//! serial refers to a successful submission on the renderer's single graphics
//! queue. A signalled fence for serial N also proves that all earlier queue
//! submissions have completed.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use serde::Serialize;

/// Диагностические метрики отложенного освобождения GPU-ресурсов.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferredRetirementSnapshot {
    pub pending_batches: usize,
    pub pending_resources: usize,
    pub retired_batches: u64,
    pub released_batches: u64,
    pub latest_retire_after_serial: u64,
    pub completed_submission_serial: u64,
}

/// Потокобезопасная часть метрик, доступная UI через runtime snapshot.
#[derive(Default)]
pub(super) struct DeferredRetirementMetrics {
    pending_batches: AtomicUsize,
    pending_resources: AtomicUsize,
    retired_batches: AtomicU64,
    released_batches: AtomicU64,
    latest_retire_after_serial: AtomicU64,
    completed_submission_serial: AtomicU64,
}

impl DeferredRetirementMetrics {
    pub fn snapshot(&self) -> DeferredRetirementSnapshot {
        DeferredRetirementSnapshot {
            pending_batches: self.pending_batches.load(Ordering::Acquire),
            pending_resources: self.pending_resources.load(Ordering::Acquire),
            retired_batches: self.retired_batches.load(Ordering::Acquire),
            released_batches: self.released_batches.load(Ordering::Acquire),
            latest_retire_after_serial: self.latest_retire_after_serial.load(Ordering::Acquire),
            completed_submission_serial: self.completed_submission_serial.load(Ordering::Acquire),
        }
    }

    fn record_retirement(&self, serial: u64, resource_count: usize) {
        self.pending_batches.fetch_add(1, Ordering::AcqRel);
        self.pending_resources.fetch_add(resource_count, Ordering::AcqRel);
        self.retired_batches.fetch_add(1, Ordering::Relaxed);
        self.latest_retire_after_serial.fetch_max(serial, Ordering::AcqRel);
    }

    fn record_release(&self, resource_count: usize) {
        self.pending_batches.fetch_sub(1, Ordering::AcqRel);
        self.pending_resources.fetch_sub(resource_count, Ordering::AcqRel);
        self.released_batches.fetch_add(1, Ordering::Relaxed);
    }

    fn record_completion(&self, serial: u64) {
        self.completed_submission_serial.fetch_max(serial, Ordering::AcqRel);
    }
}

struct RetiredResource<T> {
    retire_after_serial: u64,
    resource_count: usize,
    resource: T,
}

/// Очередь RAII-ресурсов, которые можно уничтожить только после fence watermark.
pub(super) struct DeferredDropQueue<T> {
    entries: VecDeque<RetiredResource<T>>,
    metrics: Arc<DeferredRetirementMetrics>,
}

impl<T> DeferredDropQueue<T> {
    pub fn new(metrics: Arc<DeferredRetirementMetrics>) -> Self {
        Self {
            entries: VecDeque::new(),
            metrics,
        }
    }

    /// Передаёт владение ресурсом очереди до завершения указанного submit serial.
    ///
    /// resource_count используется только для runtime diagnostics. Реальное
    /// владение остаётся у T и освобождается обычным Rust Drop на render thread.
    pub fn retire(&mut self, serial: u64, resource: T, resource_count: usize) {
        let resource_count = resource_count.max(1);

        if let Some(last) = self.entries.back() {
            debug_assert!(
                last.retire_after_serial <= serial,
                "retirement serials must be monotonic on the render thread"
            );
        }

        self.metrics.record_retirement(serial, resource_count);
        self.entries.push_back(RetiredResource {
            retire_after_serial: serial,
            resource_count,
            resource,
        });
    }

    /// Извлекает только ресурсы, чьи GPU-потребители гарантированно завершились.
    ///
    /// Возвращённые значения нужно сразу уничтожить на render thread.
    pub fn collect(&mut self, completed_serial: u64) -> Vec<T> {
        self.metrics.record_completion(completed_serial);

        let mut ready = Vec::new();

        loop {
            let can_release = self
                .entries
                .front()
                .is_some_and(|entry| entry.retire_after_serial <= completed_serial);

            if !can_release {
                break;
            }

            let Some(entry) = self.entries.pop_front() else {
                break;
            };

            self.metrics.record_release(entry.resource_count);
            ready.push(entry.resource);
        }

        ready
    }

    pub fn pending_batches(&self) -> usize {
        self.entries.len()
    }
}

impl<T> Drop for DeferredDropQueue<T> {
    fn drop(&mut self) {
        // DeviceIdleGuard объявляется после этой очереди и потому выполняет
        // device_wait_idle раньше, чем при unwind будут уничтожены её ресурсы.
        while let Some(entry) = self.entries.pop_front() {
            self.metrics.record_release(entry.resource_count);
            drop(entry.resource);
        }
    }
}

/// Связывает переиспользуемые frame fences с монотонными submission serials.
///
/// Watermark безопасен, пока все кадры renderer отправляются в одну graphics
/// queue: завершение submit N означает завершение всех предыдущих submit.
/// При появлении нескольких GPU queues понадобится отдельная зависимость для каждой.
pub(super) struct FrameFenceTracker {
    frame_serials: Vec<u64>,
    next_submission_serial: u64,
    completed_serial: u64,
}

impl FrameFenceTracker {
    pub fn new(frame_count: usize) -> Result<Self, String> {
        if frame_count == 0 {
            return Err("FrameFenceTracker requires at least one frame slot".into());
        }

        Ok(Self {
            frame_serials: vec![0; frame_count],
            next_submission_serial: 1,
            completed_serial: 0,
        })
    }

    /// Регистрирует успешный vkQueueSubmit в слоте текущего кадра.
    pub fn record_submission(&mut self, frame_index: usize) -> Result<u64, String> {
        let frame_serial = self
            .frame_serials
            .get_mut(frame_index)
            .ok_or_else(|| format!("Invalid frame fence slot: {frame_index}"))?;

        let serial = self.next_submission_serial;
        self.next_submission_serial = self
            .next_submission_serial
            .checked_add(1)
            .ok_or_else(|| "Renderer submission serial overflow".to_string())?;

        *frame_serial = serial;
        Ok(serial)
    }

    /// Вызывается только после успешного ожидания fence соответствующего слота.
    pub fn mark_frame_complete(&mut self, frame_index: usize) -> Result<u64, String> {
        let serial = *self
            .frame_serials
            .get(frame_index)
            .ok_or_else(|| format!("Invalid completed frame fence slot: {frame_index}"))?;

        self.completed_serial = self.completed_serial.max(serial);
        Ok(self.completed_serial)
    }

    /// device_wait_idle подтверждает завершение всех submit единственной queue.
    pub fn mark_device_idle(&mut self) -> u64 {
        let latest_submitted = self.next_submission_serial.saturating_sub(1);
        self.completed_serial = self.completed_serial.max(latest_submitted);
        self.completed_serial
    }

    pub fn latest_submitted_serial(&self) -> u64 {
        self.next_submission_serial.saturating_sub(1)
    }

    pub fn completed_serial(&self) -> u64 {
        self.completed_serial
    }
}

#[cfg(test)]
mod tests {
    use super::{DeferredDropQueue, DeferredRetirementMetrics, FrameFenceTracker};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct DropSignal(Arc<AtomicUsize>);

    impl Drop for DropSignal {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    #[test]
    fn frame_fences_advance_a_monotonic_submission_watermark() {
        let mut tracker = FrameFenceTracker::new(2).expect("Два frame slots должны поддерживаться");

        assert_eq!(tracker.completed_serial(), 0);
        assert_eq!(tracker.record_submission(0).expect("Submit 1"), 1);
        assert_eq!(tracker.record_submission(1).expect("Submit 2"), 2);

        // Один graphics queue: завершение submit #2 означает завершение #1.
        assert_eq!(tracker.mark_frame_complete(1).expect("Fence второго кадра"), 2);
        assert_eq!(tracker.mark_frame_complete(0).expect("Fence первого кадра"), 2);
    }

    #[test]
    fn frame_tracker_rejects_invalid_slots() {
        let mut tracker = FrameFenceTracker::new(2).expect("Создание tracker");

        assert!(tracker.record_submission(2).is_err());
        assert!(tracker.mark_frame_complete(2).is_err());
    }

    #[test]
    fn device_idle_completes_every_recorded_submission() {
        let mut tracker = FrameFenceTracker::new(2).expect("Создание tracker");
        tracker.record_submission(0).expect("Submit 1");
        tracker.record_submission(1).expect("Submit 2");

        assert_eq!(tracker.mark_device_idle(), 2);
        assert_eq!(tracker.completed_serial(), tracker.latest_submitted_serial());
    }

    #[test]
    fn resources_are_retained_until_their_submission_serial_completes() {
        let metrics = Arc::new(DeferredRetirementMetrics::default());
        let dropped = Arc::new(AtomicUsize::new(0));
        let mut queue = DeferredDropQueue::new(Arc::clone(&metrics));

        queue.retire(2, DropSignal(Arc::clone(&dropped)), 1);

        assert!(queue.collect(1).is_empty());
        assert_eq!(dropped.load(Ordering::Acquire), 0);
        assert_eq!(metrics.snapshot().pending_resources, 1);

        let ready = queue.collect(2);
        assert_eq!(ready.len(), 1);
        drop(ready);

        assert_eq!(dropped.load(Ordering::Acquire), 1);
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.pending_batches, 0);
        assert_eq!(snapshot.pending_resources, 0);
        assert_eq!(snapshot.retired_batches, 1);
        assert_eq!(snapshot.released_batches, 1);
    }

    #[test]
    fn retirement_queue_releases_only_the_completed_prefix() {
        let metrics = Arc::new(DeferredRetirementMetrics::default());
        let first = Arc::new(AtomicUsize::new(0));
        let second = Arc::new(AtomicUsize::new(0));
        let mut queue = DeferredDropQueue::new(Arc::clone(&metrics));

        queue.retire(1, DropSignal(Arc::clone(&first)), 1);
        queue.retire(3, DropSignal(Arc::clone(&second)), 1);

        drop(queue.collect(1));

        assert_eq!(first.load(Ordering::Acquire), 1);
        assert_eq!(second.load(Ordering::Acquire), 0);
        assert_eq!(metrics.snapshot().pending_batches, 1);

        drop(queue.collect(3));

        assert_eq!(second.load(Ordering::Acquire), 1);
        assert_eq!(metrics.snapshot().pending_batches, 0);
    }

    #[test]
    fn zero_submission_resources_can_be_collected_immediately() {
        let metrics = Arc::new(DeferredRetirementMetrics::default());
        let dropped = Arc::new(AtomicUsize::new(0));
        let mut queue = DeferredDropQueue::new(metrics);

        queue.retire(0, DropSignal(Arc::clone(&dropped)), 1);
        drop(queue.collect(0));

        assert_eq!(dropped.load(Ordering::Acquire), 1);
        assert_eq!(queue.pending_batches(), 0);
    }

    #[test]
    fn dropping_the_queue_releases_remaining_resources_and_metrics() {
        let metrics = Arc::new(DeferredRetirementMetrics::default());
        let dropped = Arc::new(AtomicUsize::new(0));

        {
            let mut queue = DeferredDropQueue::new(Arc::clone(&metrics));
            queue.retire(50, DropSignal(Arc::clone(&dropped)), 2);
        }

        assert_eq!(dropped.load(Ordering::Acquire), 1);
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.pending_batches, 0);
        assert_eq!(snapshot.pending_resources, 0);
        assert_eq!(snapshot.released_batches, 1);
    }
}
