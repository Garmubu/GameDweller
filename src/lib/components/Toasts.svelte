<script lang="ts">
  import { fly } from 'svelte/transition';

  import { t } from '$lib/i18n/index.svelte';
  import { dismissToast, type ToastKind, toasts } from '$lib/stores/toasts.svelte';

  import Icon, { type IconName } from './Icon.svelte';

  const icons: Record<ToastKind, IconName> = {
    info: 'info',
    success: 'check',
    warning: 'alert',
    error: 'alert',
  };

  const colors: Record<ToastKind, string> = {
    info: 'text-info',
    success: 'text-success',
    warning: 'text-warning',
    error: 'text-danger',
  };
</script>

<div class="pointer-events-none fixed right-5 bottom-5 z-50 flex w-96 flex-col gap-2" aria-live="polite">
  {#each toasts.items as toast (toast.id)}
    <div
      class="pointer-events-auto flex items-start gap-3 rounded-xl border border-line bg-panel p-3.5 shadow-panel"
      transition:fly={{ x: 24, duration: 180 }}
      role={toast.kind === 'error' ? 'alert' : 'status'}
    >
      <Icon name={icons[toast.kind]} class={['mt-0.5 shrink-0', colors[toast.kind]].join(' ')} />
      <div class="min-w-0 flex-1 text-sm">
        <p class="break-words">{toast.message}</p>
        {#if toast.action}
          {@const action = toast.action}
          <button
            class="mt-2 text-xs font-semibold text-accent hover:underline"
            onclick={() => {
              action.run();
              dismissToast(toast.id);
            }}
          >
            {action.label}
          </button>
        {/if}
      </div>
      <button
        class="rounded p-0.5 text-subtle hover:text-fg"
        onclick={() => dismissToast(toast.id)}
        aria-label={t('common.close')}
      >
        <Icon name="close" size={15} />
      </button>
    </div>
  {/each}
</div>
