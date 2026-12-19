//! Типизированная bounded command queue для единственного Vulkan render thread.
//!
//! Producer-ы (Tauri IPC / UI) отправляют только CPU-owned данные.
//! Все Vulkan handles и GPU resource mutations остаются на render thread.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::vulkan::scene::SceneObjectSpec;

pub const DEFAULT_RENDER_COMMAND_CAPACITY: usize = 256;

/// Команды изменения изолированной AssetPreview Scene.
#[derive(Debug)]
pub enum AssetPreviewRequest {
    Load {
        gta_root: String,
        model: String,
        txd_name: Option<String>,
    },
    Clear,
}

/// Режим отображения и взаимодействия Transform Gizmo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoMode {
    Hidden,
    Move,
    Rotate,
    Scale,
}

/// Все GPU-операции, поступающие извне, сериализуются этим enum.
#[derive(Debug)]
pub enum RendererCommand {
    ReplaceScene(Vec<SceneObjectSpec>),
    /// Добавляет world batch без удаления уже загруженных объектов.
    AppendScene {
        specs: Vec<SceneObjectSpec>,
        clear_existing: bool,
    },
    SetSelection { ids: Vec<String>, active_id: Option<String> },
    SetLockedObjects(Vec<String>),
    SetGizmoMode(GizmoMode),
    SetGizmoSnapSettings {
        enabled: bool,
        move_step: f32,
        rotate_step_degrees: f32,
        scale_step: f32,
    },
    SpawnModel {
        gta_root: String,
        model: String,
        position: [f32; 3],
    },
    LoadTexture {
        gta_root: String,
        txd: String,
    },
    AssetPreview(AssetPreviewRequest),
    ResetCamera,
    FocusCamera { target: [f32; 3], distance: f32 },
}

pub struct RendererCommandEnvelope {
    pub id: u64,
    pub command: RendererCommand,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererCommandQueueSnapshot {
    pub accepting: bool,
    pub pending: usize,
    pub submitted: u64,
    pub processed: u64,
    pub failed: u64,
    pub rejected: u64,
    pub discarded: u64,
    pub superseded: u64,
}

#[derive(Default)]
struct QueueMetrics {
    pending: AtomicUsize,
    submitted: AtomicU64,
    processed: AtomicU64,
    failed: AtomicU64,
    rejected: AtomicU64,
    discarded: AtomicU64,
    superseded: AtomicU64,
}

#[derive(Clone)]
pub struct RendererCommandSender {
    sender: SyncSender<RendererCommandEnvelope>,
    metrics: Arc<QueueMetrics>,
    accepting: Arc<AtomicBool>,
    next_id: Arc<AtomicU64>,
    /// Сериализует submit с close, чтобы финальный drain не пропустил гонку.
    submit_gate: Arc<Mutex<()>>,
}

pub struct RendererCommandReceiver {
    receiver: Receiver<RendererCommandEnvelope>,
    deferred: Option<RendererCommandEnvelope>,
    metrics: Arc<QueueMetrics>,
    accepting: Arc<AtomicBool>,
    submit_gate: Arc<Mutex<()>>,
}

pub fn bounded_command_queue(capacity: usize) -> (RendererCommandSender, RendererCommandReceiver) {
    let (sender, receiver) = sync_channel(capacity.max(1));
    let metrics = Arc::new(QueueMetrics::default());
    let accepting = Arc::new(AtomicBool::new(true));
    let next_id = Arc::new(AtomicU64::new(1));
    let submit_gate = Arc::new(Mutex::new(()));

    (
        RendererCommandSender {
            sender,
            metrics: Arc::clone(&metrics),
            accepting: Arc::clone(&accepting),
            next_id,
            submit_gate: Arc::clone(&submit_gate),
        },
        RendererCommandReceiver {
            receiver,
            deferred: None,
            metrics,
            accepting,
            submit_gate,
        },
    )
}

impl RendererCommandSender {
    /// Неблокирующая отправка: UI не ждёт GPU и не зависает на full queue.
    pub fn submit(&self, command: RendererCommand) -> Result<u64, String> {
        // close() ждёт завершения уже начатой отправки. После его возврата
        // ни одна новая команда физически не сможет попасть в канал.
        let _submit_guard = self
            .submit_gate
            .lock()
            .map_err(|error| format!("Renderer command queue lock poisoned: {error}"))?;

        if !self.accepting.load(Ordering::Acquire) {
            self.metrics.rejected.fetch_add(1, Ordering::Relaxed);
            return Err("Vulkan Renderer больше не принимает команды".to_string());
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.metrics.pending.fetch_add(1, Ordering::AcqRel);

        let envelope = RendererCommandEnvelope { id, command };

        match self.sender.try_send(envelope) {
            Ok(()) => {
                self.metrics.submitted.fetch_add(1, Ordering::Relaxed);
                Ok(id)
            }
            Err(TrySendError::Full(_)) => {
                self.metrics.pending.fetch_sub(1, Ordering::AcqRel);
                self.metrics.rejected.fetch_add(1, Ordering::Relaxed);
                Err("Очередь Vulkan Renderer переполнена; повтори команду позже".to_string())
            }
            Err(TrySendError::Disconnected(_)) => {
                self.metrics.pending.fetch_sub(1, Ordering::AcqRel);
                self.metrics.rejected.fetch_add(1, Ordering::Relaxed);
                self.accepting.store(false, Ordering::Release);
                Err("Vulkan render thread уже завершился".to_string())
            }
        }
    }

    /// Запрещает новые команды до начала остановки render thread.
    pub fn close(&self) {
        match self.submit_gate.lock() {
            Ok(_submit_guard) => {
                self.accepting.store(false, Ordering::Release);
            }
            Err(_) => {
                // Даже при poisoned gate блокируем новые команды.
                self.accepting.store(false, Ordering::Release);
            }
        }
    }

    pub fn snapshot(&self) -> RendererCommandQueueSnapshot {
        RendererCommandQueueSnapshot {
            accepting: self.accepting.load(Ordering::Acquire),
            pending: self.metrics.pending.load(Ordering::Acquire),
            submitted: self.metrics.submitted.load(Ordering::Relaxed),
            processed: self.metrics.processed.load(Ordering::Relaxed),
            failed: self.metrics.failed.load(Ordering::Relaxed),
            rejected: self.metrics.rejected.load(Ordering::Relaxed),
            discarded: self.metrics.discarded.load(Ordering::Relaxed),
            superseded: self.metrics.superseded.load(Ordering::Relaxed),
        }
    }
}

impl Drop for RendererCommandReceiver {
    fn drop(&mut self) {
        self.discard_pending();
    }
}

impl RendererCommandReceiver {
    /// Закрывает входной канал без возможности позднего submit после drain.
    fn close_producers(&self) {
        match self.submit_gate.lock() {
            Ok(_submit_guard) => {
                self.accepting.store(false, Ordering::Release);
            }
            Err(_) => {
                self.accepting.store(false, Ordering::Release);
            }
        }
    }

    /// Извлекает следующую команду без блокировки render loop.
    ///
    /// Последовательные AssetPreview Load/Clear запросы коалесцируются:
    /// из непрерывного участка очереди исполняется только последний.
    /// Остальные типы команд сохраняют строгий FIFO-порядок.
    pub fn try_recv(&mut self) -> Option<RendererCommandEnvelope> {
        let first = match self.deferred.take() {
            Some(command) => command,
            None => match self.receiver.try_recv() {
                Ok(command) => command,
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return None,
            },
        };

        if !matches!(&first.command, RendererCommand::AssetPreview(_)) {
            return Some(first);
        }

        let mut latest = first;
        let mut superseded = 0usize;

        loop {
            match self.receiver.try_recv() {
                Ok(next) => {
                    if matches!(&next.command, RendererCommand::AssetPreview(_)) {
                        // Новая Preview-команда заменяет предыдущую только
                        // внутри непрерывной серии, не переставляя другие команды.
                        latest = next;
                        superseded = superseded.saturating_add(1);
                    } else {
                        // Сохраняем первую команду другого типа для следующего кадра.
                        self.deferred = Some(next);
                        break;
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }

        if superseded > 0 {
            self.metrics.pending.fetch_sub(superseded, Ordering::AcqRel);
            self.metrics
                .superseded
                .fetch_add(superseded as u64, Ordering::Relaxed);
        }

        Some(latest)
    }

    /// Завершает учёт команды после исполнения на GPU thread.
    pub fn complete(&self, failed: bool) {
        self.metrics.pending.fetch_sub(1, Ordering::AcqRel);
        self.metrics.processed.fetch_add(1, Ordering::Relaxed);

        if failed {
            self.metrics.failed.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Учитывает команды, оставшиеся в очереди при shutdown.
    pub fn discard_pending(&mut self) {
        // Метод может вызываться из любого shutdown path: сначала запрещаем
        // новые producer submissions, затем очищаем уже принятые сообщения.
        self.close_producers();

        let mut discarded = if self.deferred.take().is_some() {
            1usize
        } else {
            0usize
        };

        while self.receiver.try_recv().is_ok() {
            discarded = discarded.saturating_add(1);
        }

        if discarded > 0 {
            self.metrics.pending.fetch_sub(discarded, Ordering::AcqRel);
            self.metrics
                .discarded
                .fetch_add(discarded as u64, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{bounded_command_queue, AssetPreviewRequest, RendererCommand};

    #[test]
    fn bounded_queue_preserves_fifo_and_tracks_completion() {
        let (sender, mut receiver) = bounded_command_queue(4);

        let first = sender
            .submit(RendererCommand::ResetCamera)
            .expect("Первая команда должна попасть в очередь");
        let second = sender
            .submit(RendererCommand::ResetCamera)
            .expect("Вторая команда должна попасть в очередь");

        let first_command = receiver.try_recv().expect("Первая команда должна читаться");
        let second_command = receiver.try_recv().expect("Вторая команда должна читаться");

        assert_eq!(first_command.id, first);
        assert_eq!(second_command.id, second);
        assert!(receiver.try_recv().is_none());

        receiver.complete(false);
        receiver.complete(false);

        let snapshot = sender.snapshot();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.submitted, 2);
        assert_eq!(snapshot.processed, 2);
        assert_eq!(snapshot.failed, 0);
        assert_eq!(snapshot.rejected, 0);
    }

    #[test]
    fn full_queue_rejects_without_blocking() {
        let (sender, mut receiver) = bounded_command_queue(1);

        sender
            .submit(RendererCommand::ResetCamera)
            .expect("Первая команда должна попасть в очередь");

        let error = sender
            .submit(RendererCommand::ResetCamera)
            .expect_err("Переполненная очередь должна отклонить команду");

        assert!(error.contains("переполнена"));

        let snapshot = sender.snapshot();
        assert_eq!(snapshot.pending, 1);
        assert_eq!(snapshot.submitted, 1);
        assert_eq!(snapshot.rejected, 1);

        let _ = receiver
            .try_recv()
            .expect("Команда должна оставаться в очереди");
        receiver.complete(false);
        assert_eq!(sender.snapshot().pending, 0);
    }

    #[test]
    fn closed_queue_rejects_new_commands() {
        let (sender, mut receiver) = bounded_command_queue(2);

        sender.close();

        assert!(sender.submit(RendererCommand::ResetCamera).is_err());

        let snapshot = sender.snapshot();
        assert!(!snapshot.accepting);
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.rejected, 1);

        receiver.discard_pending();
        assert_eq!(sender.snapshot().pending, 0);
    }

    #[test]
    fn consecutive_asset_preview_requests_keep_only_latest_and_preserve_fifo() {
        let (sender, mut receiver) = bounded_command_queue(8);

        sender
            .submit(RendererCommand::AssetPreview(AssetPreviewRequest::Clear))
            .expect("Первый Preview запрос должен попасть в очередь");
        let barrier_id = sender
            .submit(RendererCommand::ResetCamera)
            .expect("Команда камеры должна попасть в очередь");
        sender
            .submit(RendererCommand::AssetPreview(AssetPreviewRequest::Clear))
            .expect("Второй Preview запрос должен попасть в очередь");
        let latest_id = sender
            .submit(RendererCommand::AssetPreview(AssetPreviewRequest::Clear))
            .expect("Последний Preview запрос должен попасть в очередь");

        // Команды до ResetCamera не объединяются через границу другого типа.
        let first_preview = receiver
            .try_recv()
            .expect("Первая Preview-команда должна читаться");
        assert!(matches!(
            first_preview.command,
            RendererCommand::AssetPreview(_)
        ));
        receiver.complete(false);

        let barrier = receiver
            .try_recv()
            .expect("ResetCamera должен сохранить FIFO");
        assert_eq!(barrier.id, barrier_id);
        assert!(matches!(barrier.command, RendererCommand::ResetCamera));
        receiver.complete(false);

        // Два подряд идущих Preview после ResetCamera схлопываются в последний.
        let preview = receiver
            .try_recv()
            .expect("Последний Preview должен читаться");
        assert_eq!(preview.id, latest_id);
        assert!(matches!(preview.command, RendererCommand::AssetPreview(_)));
        assert!(receiver.try_recv().is_none());
        receiver.complete(false);

        let snapshot = sender.snapshot();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.submitted, 4);
        assert_eq!(snapshot.processed, 3);
        assert_eq!(snapshot.superseded, 1);
    }

    #[test]
    fn dropping_receiver_closes_producers_and_drains_pending_commands() {
        let (sender, receiver) = bounded_command_queue(2);

        sender
            .submit(RendererCommand::ResetCamera)
            .expect("Команда должна попасть в очередь");

        drop(receiver);

        let snapshot = sender.snapshot();
        assert!(!snapshot.accepting);
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.discarded, 1);
        assert!(sender.submit(RendererCommand::ResetCamera).is_err());
    }

    #[test]
    fn shutdown_accounts_for_unprocessed_commands() {
        let (sender, mut receiver) = bounded_command_queue(3);

        sender
            .submit(RendererCommand::ResetCamera)
            .expect("Команда должна попасть в очередь");
        sender
            .submit(RendererCommand::ResetCamera)
            .expect("Команда должна попасть в очередь");

        receiver.discard_pending();

        let snapshot = sender.snapshot();
        assert_eq!(snapshot.pending, 0);
        assert_eq!(snapshot.discarded, 2);
        assert_eq!(snapshot.processed, 0);
    }
}
