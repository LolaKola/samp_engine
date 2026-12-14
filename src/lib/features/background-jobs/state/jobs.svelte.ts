import { listen } from '@tauri-apps/api/event';

import { backgroundJobClient } from '../application/job-client';
import type {
  BackgroundJobSnapshot,
  BackgroundJobStatus
} from '../domain/contracts';

let snapshots = $state<BackgroundJobSnapshot[]>([]);
let initialization: Promise<void> | null = null;
let unlisten: (() => void) | null = null;

const TERMINAL_STATUSES = new Set<BackgroundJobStatus>([
  'succeeded',
  'failed',
  'cancelled'
]);

function upsert(snapshot: BackgroundJobSnapshot): void {
  const index = snapshots.findIndex((item) => item.id === snapshot.id);

  if (index < 0) {
    snapshots = [snapshot, ...snapshots];
    return;
  }

  snapshots = snapshots.map((item) =>
    item.id === snapshot.id ? snapshot : item
  );
}

function releaseListener(): void {
  // TypeScript не отслеживает assignment из async IIFE.
  // Локальное сужение восстанавливает точный callback type.
  const cleanup = unlisten as (() => void) | null;

  if (cleanup) {
    cleanup();
  }

  unlisten = null;
}

function delay(milliseconds: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, milliseconds));
}

/** Подключает поток событий и восстанавливает снимки после перезапуска UI. */
async function initialize(): Promise<void> {
  if (unlisten) return;
  if (initialization) return initialization;

  initialization = (async () => {
    unlisten = await listen<BackgroundJobSnapshot>(
      'background-job-updated',
      (event) => upsert(event.payload)
    );

    const initial = await backgroundJobClient.list();

    // События, пришедшие во время первого запроса, важнее старого snapshot.
    const liveById = new Map(snapshots.map((job) => [job.id, job]));
    snapshots = initial.map((job) => liveById.get(job.id) ?? job);

    for (const live of liveById.values()) {
      if (!snapshots.some((job) => job.id === live.id)) {
        snapshots = [...snapshots, live];
      }
    }
  })();

  try {
    await initialization;
  } catch (error) {
    releaseListener();
    initialization = null;
    throw error;
  }
}

/** Ожидает завершения задания и синхронизирует его события с UI state. */
async function waitFor<TResult = unknown>(
  id: string,
  pollIntervalMs = 180
): Promise<BackgroundJobSnapshot<TResult>> {
  await initialize();

  while (true) {
    let snapshot: BackgroundJobSnapshot<TResult>;

    try {
      snapshot = await backgroundJobClient.get(id) as BackgroundJobSnapshot<TResult>;
    } catch (error) {
      const cached = snapshots.find((item) => item.id === id);

      if (cached && TERMINAL_STATUSES.has(cached.status)) {
        snapshot = cached as BackgroundJobSnapshot<TResult>;
      } else {
        throw error;
      }
    }

    if (snapshot.status === 'succeeded') {
      // Не сохраняем крупный result в реактивной истории после получения.
      const completedSnapshot = snapshot;

      try {
        const acknowledged = await backgroundJobClient.acknowledgeResult(id);
        upsert(acknowledged);
      } catch {
        // Результат всё равно возвращаем вызывающему коду; повторное получение
        // не требуется, а retained history будет ограничена Rust JobManager.
        upsert({ ...snapshot, result: null });
      }

      return completedSnapshot;
    }

    upsert(snapshot);

    if (snapshot.status === 'failed') {
      throw new Error(snapshot.error ?? 'Фоновое задание завершилось с ошибкой');
    }

    if (snapshot.status === 'cancelled') {
      throw new Error(snapshot.error ?? 'Фоновое задание отменено');
    }

    await delay(pollIntervalMs);
  }
}

/** Реактивный общий центр фоновых заданий. */
export const backgroundJobs = {
  get all(): BackgroundJobSnapshot[] {
    return snapshots;
  },

  get active(): BackgroundJobSnapshot[] {
    return snapshots.filter((job) => !TERMINAL_STATUSES.has(job.status));
  },

  initialize,

  waitFor,

  async cancel(id: string): Promise<boolean> {
    const changed = await backgroundJobClient.cancel(id);
    const fresh = await backgroundJobClient.get(id);
    upsert(fresh);
    return changed;
  },

  async clearFinished(): Promise<void> {
    await backgroundJobClient.clearFinished();
    snapshots = snapshots.filter((job) => !TERMINAL_STATUSES.has(job.status));
  },

  dispose(): void {
    releaseListener();
    initialization = null;
  }
};
