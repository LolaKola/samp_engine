//! Планировщик GPU upload jobs с приоритетами, бюджетом кадра и starvation protection.
//!
//! Планировщик не вызывает Vulkan API: он определяет, какие задания render thread
//! может безопасно забрать в текущем кадре. Само исполнение остаётся на render thread.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Приоритет загрузки GPU-ресурса.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UploadPriority {
    /// Ресурс непосредственно нужен видимому объекту или текущему viewport.
    Visible,
    /// Обычная загрузка активной сцены.
    Normal,
    /// Предзагрузка, thumbnails и ресурсы фоновых панелей.
    Background,
}

impl UploadPriority {
    fn index(self) -> usize {
        match self {
            Self::Visible => 0,
            Self::Normal => 1,
            Self::Background => 2,
        }
    }

    fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Visible,
            1 => Self::Normal,
            _ => Self::Background,
        }
    }
}

/// Описание одной операции загрузки. Payload остаётся владельцем вызывающего кода.
#[derive(Debug)]
pub struct UploadJob<T> {
    pub id: u64,
    pub priority: UploadPriority,
    pub estimated_bytes: u64,
    pub payload: T,
    enqueued_frame: u64,
    sequence: u64,
}

impl<T> UploadJob<T> {
    pub fn age_frames(&self, current_frame: u64) -> u64 {
        current_frame.saturating_sub(self.enqueued_frame)
    }
}

/// Настройки ограничения GPU upload работы на один кадр.
#[derive(Debug, Clone, Copy)]
pub struct UploadBudget {
    /// Максимальный объём данных на кадр.
    pub max_bytes: u64,
    /// Максимальное число операций на кадр.
    pub max_jobs: usize,
    /// После этого возраста Background повышается до Normal,
    /// а Normal — до Visible.
    pub promotion_after_frames: u64,
}

impl Default for UploadBudget {
    fn default() -> Self {
        Self {
            max_bytes: 16 * 1024 * 1024,
            max_jobs: 4,
            promotion_after_frames: 120,
        }
    }
}

/// Снимок метрик планировщика, пригодный для UI и логирования.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UploadSchedulerMetrics {
    pub queued_jobs: usize,
    pub queued_bytes: u64,
    pub submitted_jobs: u64,
    pub submitted_bytes: u64,
    pub deferred_jobs: u64,
    pub oversized_jobs: u64,
    pub peak_queued_jobs: usize,
    pub peak_queued_bytes: u64,
    pub promoted_jobs: u64,
    /// Задания, отклонённые из-за ограничения очереди.
    pub rejected_jobs: u64,
    /// Байты заданий, отклонённых из-за ограничения очереди.
    pub rejected_bytes: u64,
}

/// Общий бюджет GPU-upload одного кадра, разделяемый всеми активными очередями.
///
/// Резервирование выполняется до вызова Vulkan submit, поэтому несколько
/// независимых подсистем не могут каждая потратить полный лимит кадра.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadFrameBudget {
    max_bytes: u64,
    remaining_bytes: u64,
    max_jobs: usize,
    remaining_jobs: usize,
}

impl UploadFrameBudget {
    /// Создаёт бюджет кадра с независимыми лимитами байтов и submit-операций.
    pub fn new(max_bytes: u64, max_jobs: usize) -> Self {
        Self {
            max_bytes,
            remaining_bytes: max_bytes,
            max_jobs,
            remaining_jobs: max_jobs,
        }
    }

    /// Резервирует выровненную по 4 байтам часть общего бюджета.
    ///
    /// Mesh VBO/EBO копируются через vkCmdCopyBuffer, поэтому offset и размер
    /// каждого chunk должны сохранять четырёхбайтовое выравнивание.
    pub fn reserve(&mut self, requested_bytes: u64) -> Option<u64> {
        if requested_bytes < 4 || self.remaining_jobs == 0 || self.remaining_bytes < 4 {
            return None;
        }

        // Не отдаём upload-у хвост бюджета, который нельзя использовать для chunk.
        let available = requested_bytes.min(self.remaining_bytes);
        let granted = available - (available % 4);
        if granted == 0 {
            return None;
        }

        self.remaining_bytes = self.remaining_bytes.saturating_sub(granted);
        self.remaining_jobs = self.remaining_jobs.saturating_sub(1);
        Some(granted)
    }

    /// Фиксирует только реально отправленную Vulkan submit операцию.
    /// Проверка выполняется после advance, который получил текущий remaining_bytes,
    /// поэтому превышение означает ошибку внутреннего учёта и возвращается наружу.
    pub fn record_submission(&mut self, submitted_bytes: u64) -> anyhow::Result<()> {
        if submitted_bytes == 0 {
            anyhow::bail!("Нельзя учитывать пустую GPU upload submission");
        }
        // Все поддерживаемые mesh upload chunks выровнены минимум по 4 байта.
        // Проверяем контракт на границе общего бюджета, чтобы ошибка планировщика
        // не привела к некорректному offset/size в последующем Vulkan copy.
        if submitted_bytes % 4 != 0 {
            anyhow::bail!(
                "Размер GPU upload submission должен быть кратен 4 байтам: {submitted_bytes}"
            );
        }
        if self.remaining_jobs == 0 {
            anyhow::bail!("GPU upload исчерпал лимит submit-операций текущего кадра");
        }

        if submitted_bytes > self.remaining_bytes {
            // Одна oversized-текстура может превысить байтовый бюджет,
            // но только если в этом кадре ещё не было других upload submission.
            // Это исключает вечное ожидание крупного raster и не позволяет
            // смешивать тяжёлую загрузку с остальными GPU-передачами кадра.
            if self.consumed_bytes() != 0 || self.consumed_jobs() != 0 {
                anyhow::bail!(
                    "GPU upload превысил общий бюджет кадра: {} байт, доступно {}",
                    submitted_bytes,
                    self.remaining_bytes
                );
            }
            self.remaining_bytes = 0;
            self.remaining_jobs = 0;
            return Ok(());
        }

        self.remaining_bytes = self.remaining_bytes.saturating_sub(submitted_bytes);
        self.remaining_jobs = self.remaining_jobs.saturating_sub(1);
        Ok(())
    }

    /// Возвращает байты, если подготовка upload завершилась до queue_submit.
    pub fn refund_bytes(&mut self, bytes: u64) {
        self.remaining_bytes = self.remaining_bytes.saturating_add(bytes).min(self.max_bytes);
    }

    /// Возвращает слот submit, если Vulkan-команда не была отправлена.
    pub fn refund_job(&mut self) {
        self.remaining_jobs = self.remaining_jobs.saturating_add(1).min(self.max_jobs);
    }

    pub fn remaining_bytes(&self) -> u64 { self.remaining_bytes }
    pub fn remaining_jobs(&self) -> usize { self.remaining_jobs }
    pub fn consumed_bytes(&self) -> u64 { self.max_bytes.saturating_sub(self.remaining_bytes) }
    pub fn consumed_jobs(&self) -> usize { self.max_jobs.saturating_sub(self.remaining_jobs) }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UploadFrameStats {
    pub submitted_jobs: usize,
    pub submitted_bytes: u64,
    pub deferred_jobs: usize,
    pub budget_exhausted: bool,
}

/// Ограничения памяти и количества ожидающих GPU upload заданий.
#[derive(Debug, Clone, Copy)]
pub struct UploadQueueLimits {
    pub max_jobs: usize,
    pub max_bytes: u64,
}

impl Default for UploadQueueLimits {
    fn default() -> Self {
        Self {
            // Защита от неконтролируемого накопления декодированных ресурсов.
            max_jobs: 4096,
            max_bytes: 512 * 1024 * 1024,
        }
    }
}

/// Очередь приоритетов. FIFO сохраняется внутри каждого эффективного приоритета.
pub struct UploadScheduler<T> {
    queues: [VecDeque<UploadJob<T>>; 3],
    budget: UploadBudget,
    limits: UploadQueueLimits,
    metrics: UploadSchedulerMetrics,
    queued_bytes: u64,
    next_sequence: u64,
    current_frame: u64,
}

impl<T> UploadScheduler<T> {
    pub fn new(budget: UploadBudget) -> Self {
        Self::with_limits(budget, UploadQueueLimits::default())
    }

    /// Создаёт планировщик с отдельными лимитами кадра и общей очереди.
    pub fn with_limits(budget: UploadBudget, limits: UploadQueueLimits) -> Self {
        Self {
            queues: std::array::from_fn(|_| VecDeque::new()),
            budget,
            limits,
            metrics: UploadSchedulerMetrics::default(),
            queued_bytes: 0,
            next_sequence: 0,
            current_frame: 0,
        }
    }

    pub fn with_default_budget() -> Self {
        Self::new(UploadBudget::default())
    }

    /// Ставит задание в очередь либо возвращает его владельцу при переполнении.
    ///
    /// Payload не теряется: вызывающий код может освободить CPU-ресурс,
    /// повторить постановку позднее или записать отказ в диагностику.
    pub fn enqueue(
        &mut self,
        id: u64,
        priority: UploadPriority,
        estimated_bytes: u64,
        payload: T,
    ) -> std::result::Result<(), UploadJob<T>> {
        let exceeds_jobs = self.queued_jobs() >= self.limits.max_jobs;
        let exceeds_bytes = estimated_bytes > self.limits.max_bytes
            || self.queued_bytes.saturating_add(estimated_bytes) > self.limits.max_bytes;

        if exceeds_jobs || exceeds_bytes {
            self.metrics.rejected_jobs = self.metrics.rejected_jobs.saturating_add(1);
            self.metrics.rejected_bytes = self.metrics.rejected_bytes.saturating_add(estimated_bytes);
            return Err(UploadJob {
                id,
                priority,
                estimated_bytes,
                payload,
                enqueued_frame: self.current_frame,
                sequence: self.next_sequence,
            });
        }

        let job = UploadJob {
            id,
            priority,
            estimated_bytes,
            payload,
            enqueued_frame: self.current_frame,
            sequence: self.next_sequence,
        };
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.queued_bytes = self.queued_bytes.saturating_add(estimated_bytes);
        self.queues[priority.index()].push_back(job);
        self.refresh_queue_metrics();
        Ok(())
    }

    /// Возвращает незавершённые задания в очередь без потери исходного FIFO-порядка.
    ///
    /// Используется, если пакетная GPU-операция не смогла быть отправлена:
    /// payload, приоритет, возраст и sequence остаются прежними.
    /// Задания, которые больше не помещаются в лимиты очереди, возвращаются
    /// вызывающему коду в rejected, чтобы он мог освободить или обработать payload.
    pub fn requeue_batch(&mut self, jobs: Vec<UploadJob<T>>) -> Vec<UploadJob<T>> {
        let mut rejected = Vec::new();
        let mut accepted: [Vec<UploadJob<T>>; 3] = std::array::from_fn(|_| Vec::new());

        // Сначала проверяем задания в исходном порядке: ранние payload получают
        // свободные слоты первыми, а не вытесняются более поздними заданиями.
        for job in jobs {
            let exceeds_jobs = self.queued_jobs()
                .saturating_add(accepted.iter().map(Vec::len).sum::<usize>())
                >= self.limits.max_jobs;
            let accepted_bytes = accepted.iter().flatten()
                .fold(0u64, |total, queued| total.saturating_add(queued.estimated_bytes));
            let exceeds_bytes = job.estimated_bytes > self.limits.max_bytes
                || self.queued_bytes
                    .saturating_add(accepted_bytes)
                    .saturating_add(job.estimated_bytes) > self.limits.max_bytes;

            if exceeds_jobs || exceeds_bytes {
                self.metrics.rejected_jobs = self.metrics.rejected_jobs.saturating_add(1);
                self.metrics.rejected_bytes = self.metrics.rejected_bytes
                    .saturating_add(job.estimated_bytes);
                rejected.push(job);
                continue;
            }

            accepted[job.priority.index()].push(job);
        }

        // Вставляем принятые задания в начало соответствующих FIFO-очередей,
        // сохраняя их исходный порядок и ставя их перед уже ожидающими заданиями.
        for (queue_index, mut jobs) in accepted.into_iter().enumerate() {
            for job in jobs.drain(..).rev() {
                self.queued_bytes = self.queued_bytes.saturating_add(job.estimated_bytes);
                self.queues[queue_index].push_front(job);
            }
        }

        self.refresh_queue_metrics();
        rejected
    }

    /// Начинает новый кадр и забирает задания в пределах бюджета.
    ///
    /// Если первое задание больше бюджета, оно всё равно допускается целиком:
    /// иначе крупный mesh/texture upload никогда не сможет выполниться.
    /// После первого задания oversized операции ждут следующего кадра.
    pub fn take_frame_batch(&mut self, frame: u64) -> (Vec<UploadJob<T>>, UploadFrameStats) {
        self.current_frame = frame.max(self.current_frame);
        let mut batch = Vec::new();
        let mut stats = UploadFrameStats::default();
        let mut remaining = self.budget.max_bytes;

        while batch.len() < self.budget.max_jobs {
            let Some((queue_index, position, promoted)) = self.next_job_position() else {
                break;
            };

            let job_bytes = self.queues[queue_index]
                .get(position)
                .map(|job| job.estimated_bytes)
                .unwrap_or(0);

            let fits = job_bytes <= remaining;
            let allow_oversized_first = batch.is_empty() && job_bytes > self.budget.max_bytes;
            if !fits && !allow_oversized_first {
                stats.budget_exhausted = true;
                break;
            }

            let Some(job) = self.queues[queue_index].remove(position) else {
                break;
            };
            self.queued_bytes = self.queued_bytes.saturating_sub(job.estimated_bytes);
            if promoted {
                self.metrics.promoted_jobs = self.metrics.promoted_jobs.saturating_add(1);
            }
            if allow_oversized_first {
                self.metrics.oversized_jobs = self.metrics.oversized_jobs.saturating_add(1);
            }
            remaining = remaining.saturating_sub(job.estimated_bytes);
            stats.submitted_jobs += 1;
            stats.submitted_bytes = stats.submitted_bytes.saturating_add(job.estimated_bytes);
            batch.push(job);
        }

        stats.deferred_jobs = self.queued_jobs();
        self.metrics.submitted_jobs = self.metrics.submitted_jobs
            .saturating_add(stats.submitted_jobs as u64);
        self.metrics.submitted_bytes = self.metrics.submitted_bytes
            .saturating_add(stats.submitted_bytes);
        self.metrics.deferred_jobs = self.metrics.deferred_jobs
            .saturating_add(stats.deferred_jobs as u64);
        self.refresh_queue_metrics();
        (batch, stats)
    }

    pub fn queued_jobs(&self) -> usize {
        self.queues.iter().map(VecDeque::len).sum()
    }

    pub fn queued_bytes(&self) -> u64 {
        self.queued_bytes
    }

    pub fn metrics(&self) -> UploadSchedulerMetrics {
        let mut snapshot = self.metrics;
        snapshot.queued_jobs = self.queued_jobs();
        snapshot.queued_bytes = self.queued_bytes;
        snapshot
    }

    pub fn set_budget(&mut self, budget: UploadBudget) {
        self.budget = budget;
    }

    /// Обновляет лимиты очереди. Уже поставленные задания не удаляются,
    /// но новые задания будут отклоняться до возвращения ниже лимита.
    pub fn set_queue_limits(&mut self, limits: UploadQueueLimits) {
        self.limits = limits;
    }

    pub fn queue_limits(&self) -> UploadQueueLimits {
        self.limits
    }

    /// Сколько байт ещё можно поставить в очередь без превышения лимита.
    pub fn remaining_queue_bytes(&self) -> u64 {
        self.limits.max_bytes.saturating_sub(self.queued_bytes)
    }

    /// Сколько свободных слотов осталось в очереди.
    pub fn remaining_queue_slots(&self) -> usize {
        self.limits.max_jobs.saturating_sub(self.queued_jobs())
    }

    pub fn clear(&mut self) -> Vec<UploadJob<T>> {
        let mut removed = Vec::with_capacity(self.queued_jobs());
        for queue in &mut self.queues {
            removed.extend(queue.drain(..));
        }
        self.queued_bytes = 0;
        self.refresh_queue_metrics();
        removed
    }

    /// Выбирает следующий upload за O(числа приоритетов), не сканируя всю очередь.
    ///
    /// Каждая очередь хранит задания в FIFO-порядке. Поэтому её первый элемент
    /// всегда не хуже последующих: он старше либо равен им по времени постановки,
    /// а значит получает не меньший aging-promotion и выигрывает при равном приоритете.
    /// Достаточно сравнить не более трёх голов очередей.
    fn next_job_position(&self) -> Option<(usize, usize, bool)> {
        let mut best: Option<(usize, UploadPriority, u64, u64, bool)> = None;

        for (queue_index, queue) in self.queues.iter().enumerate() {
            let Some(job) = queue.front() else {
                continue;
            };

            let age = job.age_frames(self.current_frame);
            let promotions = if self.budget.promotion_after_frames == 0 {
                0
            } else {
                (age / self.budget.promotion_after_frames).min(2) as usize
            };
            let effective_index = job.priority.index().saturating_sub(promotions);
            let effective_priority = UploadPriority::from_index(effective_index);
            let promoted = effective_priority != job.priority;

            let replace = best.as_ref().map_or(true, |current| {
                (effective_index, job.enqueued_frame, job.sequence)
                    < (current.1.index(), current.2, current.3)
            });

            if replace {
                best = Some((
                    queue_index,
                    effective_priority,
                    job.enqueued_frame,
                    job.sequence,
                    promoted,
                ));
            }
        }

        best.map(|(queue_index, _, _, _, promoted)| (queue_index, 0, promoted))
    }

    fn refresh_queue_metrics(&mut self) {
        let queued_jobs = self.queued_jobs();
        self.metrics.peak_queued_jobs = self.metrics.peak_queued_jobs.max(queued_jobs);
        self.metrics.peak_queued_bytes = self.metrics.peak_queued_bytes.max(self.queued_bytes);
        self.metrics.queued_jobs = queued_jobs;
        self.metrics.queued_bytes = self.queued_bytes;
    }
}

impl<T> Default for UploadScheduler<T> {
    fn default() -> Self {
        Self::with_default_budget()
    }
}

/// Одна выровненная порция GPU upload.
/// Смещение и размер измеряются в байтах; cursor не меняется до commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadChunk {
    pub offset: u64,
    pub size: u64,
    pub is_last: bool,
}

/// Транзакционный курсор разбиения большого ресурса на порции между кадрами.
/// Не вызывает Vulkan: render thread подтверждает chunk только после успешного submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadChunkCursor {
    total_bytes: u64,
    committed_bytes: u64,
    alignment: u64,
    pending: Option<UploadChunk>,
}

impl UploadChunkCursor {
    /// Создаёт курсор для непустого ресурса с обязательным выравниванием.
    pub fn new(total_bytes: u64, alignment: u64) -> std::result::Result<Self, &'static str> {
        if total_bytes == 0 { return Err("Размер upload resource не может быть нулевым"); }
        if alignment == 0 { return Err("Upload alignment не может быть нулевым"); }
        if total_bytes % alignment != 0 { return Err("Размер upload resource не соответствует alignment"); }
        Ok(Self { total_bytes, committed_bytes: 0, alignment, pending: None })
    }

    /// Планирует следующую порцию. До commit повторные вызовы возвращают тот же chunk.
    pub fn peek_chunk(&mut self, max_bytes: u64) -> std::result::Result<Option<UploadChunk>, &'static str> {
        if let Some(chunk) = self.pending { return Ok(Some(chunk)); }
        if self.is_complete() { return Ok(None); }
        if max_bytes < self.alignment { return Err("Frame upload budget меньше минимального alignment"); }
        let aligned_budget = max_bytes - (max_bytes % self.alignment);
        if aligned_budget == 0 { return Err("Frame upload budget не содержит выровненной порции"); }
        let remaining = self.total_bytes.saturating_sub(self.committed_bytes);
        let size = remaining.min(aligned_budget);
        let chunk = UploadChunk { offset: self.committed_bytes, size, is_last: size == remaining };
        self.pending = Some(chunk);
        Ok(Some(chunk))
    }

    /// Подтверждает только ранее выданную порцию после успешной GPU submission.
    pub fn commit_chunk(&mut self, chunk: UploadChunk) -> std::result::Result<(), &'static str> {
        if self.pending != Some(chunk) { return Err("Нельзя подтвердить неизвестный или устаревший upload chunk"); }
        if chunk.size == 0 || chunk.size % self.alignment != 0 { return Err("Upload chunk имеет некорректный размер или alignment"); }
        let next_offset = self.committed_bytes.checked_add(chunk.size).ok_or("Переполнение upload cursor")?;
        if next_offset > self.total_bytes || chunk.offset != self.committed_bytes { return Err("Upload chunk выходит за границы ресурса"); }
        self.committed_bytes = next_offset;
        self.pending = None;
        Ok(())
    }

    /// Отменяет план порции после ошибки staging/command buffer/submit.
    pub fn retry_chunk(&mut self) { self.pending = None; }
    pub fn total_bytes(&self) -> u64 { self.total_bytes }
    pub fn committed_bytes(&self) -> u64 { self.committed_bytes }
    pub fn remaining_bytes(&self) -> u64 { self.total_bytes.saturating_sub(self.committed_bytes) }
    pub fn is_complete(&self) -> bool { self.committed_bytes == self.total_bytes }
    pub fn has_pending_chunk(&self) -> bool { self.pending.is_some() }
}

/// RAII-резервация chunk: любая ошибка до успешного queue_submit
/// автоматически возвращает диапазон курсору для безопасного повтора.
pub struct UploadChunkReservation<'a> {
    cursor: &'a mut UploadChunkCursor,
    chunk: UploadChunk,
    armed: bool,
}

impl<'a> UploadChunkReservation<'a> {
    /// Резервирует диапазон под текущий бюджет кадра.
    pub fn new(cursor: &'a mut UploadChunkCursor, frame_budget: u64) -> std::result::Result<Self, &'static str> {
        let chunk = cursor.peek_chunk(frame_budget)?
            .ok_or("Upload cursor не содержит незавершённых chunks")?;
        Ok(Self { cursor, chunk, armed: true })
    }
    pub fn chunk(&self) -> UploadChunk { self.chunk }
    /// Передаёт chunk GPU только после успешного queue_submit.
    pub fn commit_submission(mut self) { self.armed = false; }
}

impl Drop for UploadChunkReservation<'_> {
    fn drop(&mut self) {
        if self.armed { self.cursor.retry_chunk(); }
    }
}

/// Неблокирующий измеритель CPU-времени подготовки одного upload batch.
pub struct UploadBatchTimer {
    started_at: Instant,
}

impl UploadBatchTimer {
    pub fn start() -> Self {
        Self { started_at: Instant::now() }
    }

    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::{UploadFrameBudget, UploadJob, UploadPriority, UploadQueueLimits, UploadScheduler};

    #[test]
    fn shared_frame_budget_prevents_independent_uploads_from_overspending() {
        let mut budget = UploadFrameBudget::new(100, 2);
        assert_eq!(budget.reserve(80), Some(80));
        assert_eq!(budget.reserve(80), Some(20));
        assert_eq!(budget.reserve(1), None);
        assert_eq!(budget.consumed_bytes(), 100);
        assert_eq!(budget.consumed_jobs(), 2);
    }

    #[test]
    fn shared_frame_budget_counts_only_real_submissions() {
        let mut budget = UploadFrameBudget::new(128, 2);

        // Fence polling не вызывает record_submission и не расходует лимиты.
        assert_eq!(budget.remaining_bytes(), 128);
        assert_eq!(budget.remaining_jobs(), 2);

        budget.record_submission(48).expect("first submit");
        assert_eq!(budget.remaining_bytes(), 80);
        assert_eq!(budget.remaining_jobs(), 1);

        budget.record_submission(80).expect("second submit");
        assert_eq!(budget.remaining_bytes(), 0);
        assert_eq!(budget.remaining_jobs(), 0);
        assert!(budget.record_submission(4).is_err());
    }

    #[test]
    fn shared_frame_budget_rejects_unaligned_submission() {
        let mut budget = UploadFrameBudget::new(64, 2);
        assert!(budget.record_submission(6).is_err());
        assert_eq!(budget.remaining_bytes(), 64);
        assert_eq!(budget.remaining_jobs(), 2);
    }

    #[test]
    fn shared_frame_budget_allows_one_oversized_submission_when_frame_is_idle() {
        let mut budget = UploadFrameBudget::new(32, 2);
        budget.record_submission(36).expect("oversized upload is isolated");
        assert_eq!(budget.remaining_bytes(), 0);
        assert_eq!(budget.remaining_jobs(), 0);
        assert_eq!(budget.consumed_bytes(), 32);
        assert_eq!(budget.consumed_jobs(), 2);
        assert!(budget.record_submission(4).is_err());
    }

    #[test]
    fn shared_frame_budget_rejects_oversized_submission_after_other_upload() {
        let mut budget = UploadFrameBudget::new(64, 2);
        budget.record_submission(16).expect("first upload");
        assert!(budget.record_submission(80).is_err());
        assert_eq!(budget.remaining_bytes(), 48);
        assert_eq!(budget.remaining_jobs(), 1);
    }

    #[test]
    fn shared_frame_budget_rejects_submission_larger_than_remaining_bytes() {
        // Сначала расходуем часть бюджета, чтобы oversized submit проверялся
        // относительно остатка, а не относительно пустого кадра.
        let mut budget = UploadFrameBudget::new(64, 2);
        budget.record_submission(32).expect("first upload");

        assert!(budget.record_submission(36).is_err());
        assert_eq!(budget.remaining_bytes(), 32);
        assert_eq!(budget.remaining_jobs(), 1);
    }

    #[test]
    fn shared_frame_budget_reservations_preserve_four_byte_alignment() {
        let mut budget = UploadFrameBudget::new(101, 2);

        assert_eq!(budget.reserve(99), Some(96));
        assert_eq!(budget.remaining_bytes(), 5);
        assert_eq!(budget.reserve(5), Some(4));
        assert_eq!(budget.remaining_bytes(), 1);
        assert_eq!(budget.reserve(1), None);
        assert_eq!(budget.consumed_jobs(), 2);
    }

    #[test]
    fn shared_frame_budget_refunds_failed_upload_reservations() {
        let mut budget = UploadFrameBudget::new(64, 1);
        assert_eq!(budget.reserve(48), Some(48));
        budget.refund_bytes(48);
        budget.refund_job();
        assert_eq!(budget.remaining_bytes(), 64);
        assert_eq!(budget.remaining_jobs(), 1);
        assert_eq!(budget.reserve(64), Some(64));
    }

    #[test]
    fn shared_frame_budget_rejects_empty_and_exhausted_reservations() {
        let mut budget = UploadFrameBudget::new(16, 1);
        assert_eq!(budget.reserve(0), None);
        assert_eq!(budget.reserve(16), Some(16));
        assert_eq!(budget.reserve(4), None);
        assert_eq!(budget.reserve(1), None);
    }

    #[test]
    fn upload_chunk_reservation_retries_automatically_when_dropped() {
        let mut cursor = UploadChunkCursor::new(64, 4).expect("valid cursor");
        {
            let reservation = UploadChunkReservation::new(&mut cursor, 32).expect("reserve");
            assert_eq!(reservation.chunk().size, 32);
        }
        assert!(!cursor.has_pending_chunk());
        assert_eq!(cursor.committed_bytes(), 0);
        assert_eq!(cursor.peek_chunk(16).expect("retry").expect("chunk").size, 16);
    }

    #[test]
    fn upload_chunk_reservation_keeps_chunk_after_successful_submission() {
        let mut cursor = UploadChunkCursor::new(64, 4).expect("valid cursor");
        let reservation = UploadChunkReservation::new(&mut cursor, 32).expect("reserve");
        let submitted = reservation.chunk();
        reservation.commit_submission();
        assert_eq!(cursor.peek_chunk(8).expect("pending").expect("chunk"), submitted);
        cursor.commit_chunk(submitted).expect("commit");
        assert_eq!(cursor.committed_bytes(), 32);
    }

    use super::*;

    fn budget(max_bytes: u64, max_jobs: usize, promotion_after_frames: u64) -> UploadBudget {
        UploadBudget { max_bytes, max_jobs, promotion_after_frames }
    }

    #[test]
    fn upload_chunk_cursor_splits_resource_by_aligned_frame_budget() {
        let mut cursor = UploadChunkCursor::new(100, 4).expect("valid cursor");
        let first = cursor.peek_chunk(34).expect("plan").expect("first");
        assert_eq!(first, UploadChunk { offset: 0, size: 32, is_last: false });
        cursor.commit_chunk(first).expect("commit first");
        let second = cursor.peek_chunk(34).expect("plan").expect("second");
        assert_eq!(second, UploadChunk { offset: 32, size: 32, is_last: false });
        cursor.commit_chunk(second).expect("commit second");
        let last = cursor.peek_chunk(64).expect("plan").expect("last");
        assert_eq!(last, UploadChunk { offset: 64, size: 36, is_last: true });
        cursor.commit_chunk(last).expect("commit last");
        assert!(cursor.is_complete());
        assert_eq!(cursor.remaining_bytes(), 0);
    }

    #[test]
    fn upload_chunk_cursor_does_not_advance_before_commit() {
        let mut cursor = UploadChunkCursor::new(64, 4).expect("valid cursor");
        let first = cursor.peek_chunk(16).expect("plan").expect("chunk");
        assert_eq!(cursor.peek_chunk(32).expect("repeat").expect("same chunk"), first);
        assert_eq!(cursor.committed_bytes(), 0);
        assert_eq!(cursor.remaining_bytes(), 64);
    }

    #[test]
    fn upload_chunk_cursor_retries_failed_submission_without_losing_progress() {
        let mut cursor = UploadChunkCursor::new(48, 4).expect("valid cursor");
        let failed = cursor.peek_chunk(16).expect("plan").expect("chunk");
        cursor.retry_chunk();
        let retried = cursor.peek_chunk(8).expect("retry plan").expect("chunk");
        assert_eq!(retried, UploadChunk { offset: 0, size: 8, is_last: false });
        assert_ne!(failed, retried);
        cursor.commit_chunk(retried).expect("retry commit");
        assert_eq!(cursor.committed_bytes(), 8);
    }

    #[test]
    fn upload_chunk_cursor_rejects_forged_or_out_of_order_commit() {
        let mut cursor = UploadChunkCursor::new(32, 4).expect("valid cursor");
        let planned = cursor.peek_chunk(16).expect("plan").expect("chunk");
        let forged = UploadChunk { offset: 4, ..planned };
        assert!(cursor.commit_chunk(forged).is_err());
        assert_eq!(cursor.committed_bytes(), 0);
        cursor.commit_chunk(planned).expect("valid commit");
    }

    #[test]
    fn upload_chunk_cursor_rejects_invalid_size_and_alignment() {
        assert!(UploadChunkCursor::new(0, 4).is_err());
        assert!(UploadChunkCursor::new(10, 4).is_err());
        assert!(UploadChunkCursor::new(16, 0).is_err());
        let mut cursor = UploadChunkCursor::new(16, 4).expect("valid cursor");
        assert!(cursor.peek_chunk(3).is_err());
        assert!(!cursor.has_pending_chunk());
    }

    #[test]
    fn requeue_restores_original_fifo_order_and_payloads() {
        let mut scheduler = UploadScheduler::new(budget(1024, 8, 100));
        assert!(scheduler.enqueue(1, UploadPriority::Normal, 10, "first").is_ok());
        assert!(scheduler.enqueue(2, UploadPriority::Visible, 20, "visible").is_ok());
        assert!(scheduler.enqueue(3, UploadPriority::Normal, 30, "second").is_ok());

        let (batch, _) = scheduler.take_frame_batch(7);
        assert_eq!(batch.iter().map(|job| job.id).collect::<Vec<_>>(), vec![2, 1, 3]);
        assert!(scheduler.requeue_batch(batch).is_empty());

        let (restored, _) = scheduler.take_frame_batch(8);
        assert_eq!(restored.iter().map(|job| job.id).collect::<Vec<_>>(), vec![2, 1, 3]);
        assert_eq!(
            restored.into_iter().map(|job| job.payload).collect::<Vec<_>>(),
            vec!["visible", "first", "second"]
        );
    }

    #[test]
    fn requeue_respects_queue_limits_and_returns_rejected_payloads() {
        let mut scheduler = UploadScheduler::with_limits(
            budget(1024, 8, 100),
            UploadQueueLimits { max_jobs: 1, max_bytes: 64 },
        );
        let mut jobs = Vec::new();
        for id in 0..2 {
            jobs.push(UploadJob {
                id,
                priority: UploadPriority::Background,
                estimated_bytes: 32,
                payload: id,
                enqueued_frame: 3,
                sequence: id,
            });
        }

        let rejected = scheduler.requeue_batch(jobs);
        assert_eq!(scheduler.queued_jobs(), 1);
        assert_eq!(scheduler.queued_bytes(), 32);
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].payload, 1);

        let metrics = scheduler.metrics();
        assert_eq!(metrics.rejected_jobs, 1);
        assert_eq!(metrics.rejected_bytes, 32);
    }

    #[test]
    fn visible_jobs_are_selected_before_normal_and_background() {
        let mut scheduler = UploadScheduler::new(budget(1024, 8, 100));
        scheduler.enqueue(1, UploadPriority::Background, 10, "background").expect("тестовая задача должна помещаться в очередь");
        scheduler.enqueue(2, UploadPriority::Normal, 10, "normal").expect("тестовая задача должна помещаться в очередь");
        scheduler.enqueue(3, UploadPriority::Visible, 10, "visible").expect("тестовая задача должна помещаться в очередь");
        let (batch, _) = scheduler.take_frame_batch(1);
        assert_eq!(batch.iter().map(|job| job.id).collect::<Vec<_>>(), vec![3, 2, 1]);
    }

    #[test]
    fn fifo_is_preserved_inside_same_priority() {
        let mut scheduler = UploadScheduler::new(budget(1024, 8, 100));
        for id in 0..5 {
            scheduler.enqueue(id, UploadPriority::Normal, 1, id).expect("тестовая задача должна помещаться в очередь");
        }
        let (batch, _) = scheduler.take_frame_batch(1);
        assert_eq!(batch.iter().map(|job| job.id).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn byte_budget_defers_jobs_until_next_frame() {
        let mut scheduler = UploadScheduler::new(budget(100, 8, 100));
        scheduler.enqueue(1, UploadPriority::Visible, 70, ()).expect("тестовая задача должна помещаться в очередь");
        scheduler.enqueue(2, UploadPriority::Visible, 60, ()).expect("тестовая задача должна помещаться в очередь");
        let (first, stats) = scheduler.take_frame_batch(1);
        assert_eq!(first.len(), 1);
        assert_eq!(stats.submitted_bytes, 70);
        assert!(stats.budget_exhausted);
        assert_eq!(scheduler.queued_jobs(), 1);
        let (second, _) = scheduler.take_frame_batch(2);
        assert_eq!(second[0].id, 2);
    }

    #[test]
    fn job_limit_is_enforced() {
        let mut scheduler = UploadScheduler::new(budget(1024, 2, 100));
        for id in 0..4 {
            scheduler.enqueue(id, UploadPriority::Visible, 1, ()).expect("тестовая задача должна помещаться в очередь");
        }
        let (batch, stats) = scheduler.take_frame_batch(1);
        assert_eq!(batch.len(), 2);
        assert_eq!(stats.deferred_jobs, 2);
    }

    #[test]
    fn oversized_job_is_allowed_alone_to_avoid_deadlock() {
        let mut scheduler = UploadScheduler::new(budget(64, 4, 100));
        scheduler.enqueue(1, UploadPriority::Visible, 256, ()).expect("тестовая задача должна помещаться в очередь");
        scheduler.enqueue(2, UploadPriority::Visible, 1, ()).expect("тестовая задача должна помещаться в очередь");
        let (batch, _) = scheduler.take_frame_batch(1);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].id, 1);
        assert_eq!(scheduler.metrics().oversized_jobs, 1);
    }

    #[test]
    fn old_background_job_is_promoted_and_cannot_starve() {
        let mut scheduler = UploadScheduler::new(budget(1024, 1, 3));
        scheduler.enqueue(1, UploadPriority::Background, 1, ()).expect("тестовая задача должна помещаться в очередь");
        scheduler.enqueue(2, UploadPriority::Visible, 1, ()).expect("тестовая задача должна помещаться в очередь");
        let (initial, _) = scheduler.take_frame_batch(1);
        assert_eq!(initial.iter().map(|job| job.id).collect::<Vec<_>>(), vec![2]);

        scheduler.enqueue(3, UploadPriority::Visible, 1, ()).expect("тестовая задача должна помещаться в очередь");
        let (next, _) = scheduler.take_frame_batch(7);
        assert_eq!(next[0].id, 1);
        assert_eq!(scheduler.metrics().promoted_jobs, 1);
    }

    #[test]
    fn metrics_track_queue_and_submission_peaks() {
        let mut scheduler = UploadScheduler::new(budget(10, 1, 100));
        scheduler.enqueue(1, UploadPriority::Normal, 7, ()).expect("тестовая задача должна помещаться в очередь");
        scheduler.enqueue(2, UploadPriority::Normal, 8, ()).expect("тестовая задача должна помещаться в очередь");
        let before = scheduler.metrics();
        assert_eq!(before.queued_jobs, 2);
        assert_eq!(before.queued_bytes, 15);
        assert_eq!(before.peak_queued_jobs, 2);
        assert_eq!(before.peak_queued_bytes, 15);
        let (batch, _) = scheduler.take_frame_batch(1);
        assert_eq!(batch.len(), 1);
        let after = scheduler.metrics();
        assert_eq!(after.submitted_jobs, 1);
        assert_eq!(after.submitted_bytes, 7);
        assert_eq!(after.queued_bytes, 8);
    }

    #[test]
    fn queue_limits_reject_jobs_without_losing_payload() {
        let limits = UploadQueueLimits { max_jobs: 2, max_bytes: 100 };
        let mut scheduler = UploadScheduler::with_limits(budget(64, 1, 100), limits);

        assert!(scheduler.enqueue(1, UploadPriority::Visible, 40, "first").is_ok());
        assert!(scheduler.enqueue(2, UploadPriority::Normal, 50, "second").is_ok());

        let rejected = scheduler.enqueue(3, UploadPriority::Background, 1, "preserved");
        let rejected = rejected.expect_err("лимит количества должен отклонить третье задание");

        assert_eq!(rejected.id, 3);
        assert_eq!(rejected.payload, "preserved");
        assert_eq!(scheduler.queued_jobs(), 2);
        assert_eq!(scheduler.queued_bytes(), 90);
        assert_eq!(scheduler.metrics().rejected_jobs, 1);
        assert_eq!(scheduler.metrics().rejected_bytes, 1);
    }

    #[test]
    fn queue_byte_limit_rejects_oversized_payload_before_allocation() {
        let limits = UploadQueueLimits { max_jobs: 8, max_bytes: 32 };
        let mut scheduler = UploadScheduler::with_limits(budget(32, 4, 100), limits);

        let rejected = scheduler.enqueue(7, UploadPriority::Visible, 33, vec![1u8; 4]);
        let rejected = rejected.expect_err("задание больше всего лимита очереди");

        assert_eq!(rejected.id, 7);
        assert_eq!(rejected.payload, vec![1, 1, 1, 1]);
        assert_eq!(scheduler.queued_jobs(), 0);
        assert_eq!(scheduler.queued_bytes(), 0);
        assert_eq!(scheduler.remaining_queue_bytes(), 32);
    }

    #[test]
    fn queue_capacity_is_released_after_frame_batch_is_taken() {
        let limits = UploadQueueLimits { max_jobs: 1, max_bytes: 16 };
        let mut scheduler = UploadScheduler::with_limits(budget(16, 1, 100), limits);

        assert!(scheduler.enqueue(1, UploadPriority::Normal, 16, ()).is_ok());
        assert_eq!(scheduler.remaining_queue_slots(), 0);
        assert_eq!(scheduler.remaining_queue_bytes(), 0);

        let (batch, _) = scheduler.take_frame_batch(1);
        assert_eq!(batch.len(), 1);
        assert_eq!(scheduler.remaining_queue_slots(), 1);
        assert_eq!(scheduler.remaining_queue_bytes(), 16);
        assert!(scheduler.enqueue(2, UploadPriority::Normal, 16, ()).is_ok());
    }

    #[test]
    fn clear_returns_payloads_and_resets_pending_counters() {
        let mut scheduler = UploadScheduler::new(budget(1024, 8, 100));
        scheduler.enqueue(1, UploadPriority::Normal, 10, "a").expect("тестовая задача должна помещаться в очередь");
        scheduler.enqueue(2, UploadPriority::Background, 20, "b").expect("тестовая задача должна помещаться в очередь");
        let removed = scheduler.clear();
        assert_eq!(removed.len(), 2);
        assert_eq!(scheduler.queued_jobs(), 0);
        assert_eq!(scheduler.queued_bytes(), 0);
    }
}
