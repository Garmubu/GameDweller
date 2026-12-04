<script lang="ts">
  import type { Snippet } from 'svelte';
  import { fade, scale } from 'svelte/transition';

  import { t } from '$lib/i18n/index.svelte';

  import Icon from './Icon.svelte';

  interface Props {
    open: boolean;
    title?: string;
    /** Tailwind max-width class of the dialog. */
    size?: string;
    onclose: () => void;
    children: Snippet;
    footer?: Snippet;
  }

  let { open, title, size = 'max-w-lg', onclose, children, footer }: Props = $props();

  let dialog = $state<HTMLDivElement | null>(null);

  $effect(() => {
    if (open && dialog) {
      dialog.focus();
    }
  });

  function onkeydown(event: KeyboardEvent) {
    if (open && event.key === 'Escape') {
      event.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window {onkeydown} />

{#if open}
  <div
    class="fixed inset-0 z-40 flex items-center justify-center bg-black/60 p-6 backdrop-blur-sm"
    transition:fade={{ duration: 120 }}
    role="presentation"
    onclick={(event) => {
      if (event.target === event.currentTarget) onclose();
    }}
  >
    <div
      bind:this={dialog}
      class={[
        'flex max-h-full w-full flex-col overflow-hidden rounded-2xl border border-line bg-panel shadow-panel outline-none',
        size,
      ]}
      role="dialog"
      aria-modal="true"
      aria-label={title}
      tabindex="-1"
      transition:scale={{ start: 0.97, duration: 140 }}
    >
      {#if title}
        <div class="flex items-center justify-between gap-4 border-b border-line px-5 py-4">
          <h2 class="truncate text-base font-semibold">{title}</h2>
          <button class="btn btn-ghost btn-sm" onclick={onclose} aria-label={t('common.close')}>
            <Icon name="close" size={16} />
          </button>
        </div>
      {/if}
      <div class="min-h-0 flex-1 overflow-y-auto">
        {@render children()}
      </div>
      {#if footer}
        <div class="flex justify-end gap-2 border-t border-line px-5 py-3.5">
          {@render footer()}
        </div>
      {/if}
    </div>
  </div>
{/if}
