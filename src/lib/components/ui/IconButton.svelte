
<script lang="ts">
    import type { Component } from 'svelte';

    type Props = {
        icon: Component<any>;
        label: string;
        title?: string;
        variant?: 'default' | 'ghost' | 'accent';
        size?: 'sm' | 'md' | 'lg';
        pressed?: boolean;
        expanded?: boolean;
        controls?: string;
        disabled?: boolean;
        onclick?: (event: MouseEvent) => void;
    };

    let {
        icon: Icon,
        label,
        title,
        variant = 'default',
        size = 'md',
        pressed,
        expanded,
        controls,
        disabled = false,
        onclick
    }: Props = $props();

    let iconSize = $derived(
        size === 'sm' ? 14 : size === 'lg' ? 20 : 17
    );
</script>

<button
    type="button"
    class="se-icon-button"
    class:default={variant === 'default'}
    class:ghost={variant === 'ghost'}
    class:accent={variant === 'accent'}
    class:small={size === 'sm'}
    class:medium={size === 'md'}
    class:large={size === 'lg'}
    class:active={pressed === true}
    aria-label={label}
    aria-pressed={pressed}
    aria-expanded={expanded}
    aria-controls={controls}
    title={title ?? label}
    disabled={disabled}
    onclick={onclick}
>
    <Icon
        size={iconSize}
        strokeWidth={1.8}
    />
</button>

<style>
    .se-icon-button {
        display: grid;
        place-items: center;

        flex-shrink: 0;

        padding: 0;

        border: 1px solid transparent;
        border-radius: 8px;

        cursor: pointer;

        transition:
            color 0.17s ease,
            background 0.17s ease,
            border-color 0.17s ease,
            box-shadow 0.17s ease,
            transform 0.17s ease;
    }

    .small {
        width: 27px;
        height: 27px;
    }

    .medium {
        width: 32px;
        height: 32px;
    }

    .large {
        width: 38px;
        height: 38px;
    }

    .default {
        color: var(--text-secondary);
        background: var(--bg-tertiary);
        border-color: var(--border-color);
    }

    .default:hover:not(:disabled) {
        color: var(--accent-primary);
        background: var(--accent-soft);
        border-color: var(--accent-primary);
    }

    .ghost {
        color: var(--text-secondary);
        background: transparent;
    }

    .ghost:hover:not(:disabled) {
        color: var(--text-primary);
        background: var(--bg-tertiary);
    }

    .accent {
        color: var(--accent-primary);
        background: var(--accent-soft);
        border-color: var(--glass-border);
    }

    .accent:hover:not(:disabled) {
        box-shadow: 0 0 12px var(--accent-glow);
        border-color: var(--accent-primary);
    }

    .active {
        color: var(--accent-primary);
        background: var(--accent-soft);
        border-color: var(--accent-primary);
    }

    .se-icon-button:active:not(:disabled) {
        transform: scale(0.93);
    }

    .se-icon-button:disabled {
        opacity: 0.4;
        cursor: not-allowed;
    }

    .se-icon-button :global(svg) {
        flex-shrink: 0;
    }
</style>
