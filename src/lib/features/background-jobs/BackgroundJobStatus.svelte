<script lang="ts">
  import { onMount } from 'svelte';

  import {
    backgroundJobs,
    type BackgroundJobKind
  } from '$lib/features/background-jobs';
  import { projectSession } from '$lib/features/workspace/state/project-session';

  const labels: Record<BackgroundJobKind, string> = {
    asset_catalog_scan: 'Asset Browser',
    pawn_workspace_index: 'Pawn Workspace',
    pawn_compile: 'Pawn Compiler',
    vulkan_operation: 'Vulkan Renderer',
    project_operation: 'Project'
  };

  let activeJobs = $derived(
    backgroundJobs.active.filter((job) =>
      job.scope !== 'project' ||
      (job.project_session_id !== null &&
        job.project_session_id === $projectSession?.id)
    )
  );
  let currentJob = $derived(activeJobs[0] ?? null);

  onMount(() => {
    void backgroundJobs.initialize().catch((error) => {
      console.error('Не удалось подключить Background Job Center:', error);
    });
  });

  async function cancelCurrentJob(): Promise<void> {
    if (!currentJob?.can_cancel) return;

    try {
      await backgroundJobs.cancel(currentJob.id);
    } catch (error) {
      console.error('Не удалось отменить фоновое задание:', error);
    }
  }
</script>

{#if currentJob}
  <div class="background-job-status" title={currentJob.progress.message ?? labels[currentJob.kind]}>
    <span class="job-indicator"></span>

    <span class="job-name">
      {labels[currentJob.kind]}
    </span>

    {#if currentJob.progress.message}
      <span class="job-message">{currentJob.progress.message}</span>
    {/if}

    {#if activeJobs.length > 1}
      <span class="job-count">+{activeJobs.length - 1}</span>
    {/if}

    {#if currentJob.progress.percent !== null}
      <span
        class="job-progress"
        role="progressbar"
        aria-label="Прогресс фонового задания"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={currentJob.progress.percent}
      >
        <span style:width={`${currentJob.progress.percent}%`}></span>
      </span>
    {:else}
      <span class="job-indeterminate" aria-hidden="true"></span>
    {/if}

    <button
      type="button"
      class="job-cancel"
      disabled={!currentJob.can_cancel}
      aria-label="Отменить фоновое задание"
      title="Отменить задание"
      onclick={cancelCurrentJob}
    >
      Отмена
    </button>
  </div>
{/if}

<style>
  .background-job-status {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    max-width: min(460px, 42vw);
    color: var(--text-secondary);
    font-size: 11px;
  }

  .job-indicator {
    width: 7px;
    height: 7px;
    flex: 0 0 7px;
    border-radius: 50%;
    background: var(--accent-primary);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent-primary) 16%, transparent);
    animation: job-pulse 1.4s ease-in-out infinite;
  }

  .job-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .job-message {
    min-width: 0;
    max-width: 180px;
    overflow: hidden;
    color: var(--text-muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .job-count {
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  .job-progress,
  .job-indeterminate {
    position: relative;
    display: block;
    width: 52px;
    height: 3px;
    flex: 0 0 52px;
    overflow: hidden;
    border-radius: 99px;
    background: var(--border-subtle);
  }

  .job-progress > span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--accent-primary);
    transition: width 160ms ease;
  }

  .job-indeterminate::after {
    position: absolute;
    inset: 0 auto 0 -35%;
    width: 35%;
    content: '';
    border-radius: inherit;
    background: var(--accent-primary);
    animation: job-scan 1.1s ease-in-out infinite;
  }

  .job-cancel {
    padding: 2px 6px;
    border: 1px solid var(--border-subtle);
    border-radius: 4px;
    color: var(--text-secondary);
    background: transparent;
    cursor: pointer;
    font: inherit;
  }

  .job-cancel:hover:not(:disabled) {
    color: var(--text-primary);
    border-color: var(--border-strong);
  }

  .job-cancel:disabled {
    opacity: 0.45;
    cursor: default;
  }

  @keyframes job-pulse {
    50% { opacity: 0.45; }
  }

  @keyframes job-scan {
    from { transform: translateX(0); }
    to { transform: translateX(390%); }
  }

  @media (prefers-reduced-motion: reduce) {
    .job-indicator,
    .job-indeterminate::after {
      animation: none;
    }
  }
</style>
