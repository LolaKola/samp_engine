
<script lang="ts">
    import type { Snippet } from 'svelte';

    type ButtonVariant =
        | 'primary'
        | 'secondary'
        | 'ghost'
        | 'danger';

    type ButtonSize =
        | 'sm'
        | 'md'
        | 'lg';

    type Props = {
        variant?: ButtonVariant;
        size?: ButtonSize;
        type?: 'button' | 'submit' | 'reset';
        disabled?: boolean;
        loading?: boolean;
        block?: boolean;
        ariaLabel?: string;
        children?: Snippet;
        onclick?: (event: MouseEvent) => void;
    };

    let {
        variant = 'secondary',
        size = 'md',
        type = 'button',
        disabled = false,
        loading = false,
        block = false,
        ariaLabel,
        children,
        onclick
    }: Props = $props();
</script>

<button
    {type}
    disabled={disabled || loading}
    aria-label={ariaLabel}
    aria-busy={loading}
    class="se-button"
    class:primary={variant === 'primary'}
    class:secondary={variant === 'secondary'}
    class:ghost={variant === 'ghost'}
    class:danger={variant === 'danger'}
    class:small={size === 'sm'}
    class:medium={size === 'md'}
    class:large={size === 'lg'}
    class:block
    onclick={onclick}
>
    {#if loading}
        <span class="spinner" aria-hidden="true"></span>
    {/if}

    <span class="button-content">
        {@render children?.()}
    </span>
</button>

<style>
    .se-button {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;

        flex-shrink: 0;

        border: 1px solid transparent;
        border-radius: var(--radius);

        font-family: var(--font-ui);
        font-weight: 600;
        white-space: nowrap;

        cursor: pointer;
        user-select: none;

        transition:
            background 0.18s ease,
            color 0.18s ease,
            border-color 0.18s ease,
            box-shadow 0.18s ease,
            transform 0.18s ease;
    }

    .small {
        min-height: 28px;
        padding: 0 9px;
        font-size: 11px;
    }

    .medium {
        min-height: 34px;
        padding: 0 13px;
        font-size: 12px;
    }

    .large {
        min-height: 40px;
        padding: 0 17px;
        font-size: 13px;
    }

    .primary {
        color: white;
        background: var(--gradient-accent);
        border-color: var(--accent-primary);
        box-shadow: 0 3px 12px var(--accent-glow);
    }

    .primary:hover:not(:disabled) {
        filter: brightness(1.09);
        box-shadow: 0 5px 18px var(--accent-glow);
    }

    .secondary {
        color: var(--text-primary);
        background: var(--bg-tertiary);
        border-color: var(--border-color);
    }

    .secondary:hover:not(:disabled) {
        border-color: var(--accent-primary);
        background: var(--accent-soft);
        color: var(--accent-primary);
    }

    .ghost {
        color: var(--text-secondary);
        background: transparent;
        border-color: transparent;
    }

    .ghost:hover:not(:disabled) {
        color: var(--text-primary);
        background: var(--bg-tertiary);
    }

    .danger {
        color: var(--danger);
        background: var(--danger-soft);
        border-color: rgba(239, 98, 104, 0.2);
    }

    .danger:hover:not(:disabled) {
        border-color: var(--danger);
        box-shadow: 0 0 12px rgba(239, 98, 104, 0.12);
    }

    .block {
        width: 100%;
    }

    .se-button:active:not(:disabled) {
        transform: scale(0.98);
    }

    .se-button:disabled {
        opacity: 0.48;
        cursor: not-allowed;
        box-shadow: none;
    }

    .button-content {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
    }

    .spinner {
        width: 13px;
        height: 13px;

        border: 2px solid currentColor;
        border-right-color: transparent;
        border-radius: 50%;

        animation: button-spin 0.7s linear infinite;
    }

    @keyframes button-spin {
        to {
            transform: rotate(360deg);
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .se-button,
        .spinner {
            animation-duration: 2s;
            transition-duration: 0.01ms;
        }
    }
</style>
