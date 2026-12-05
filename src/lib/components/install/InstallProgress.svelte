<script lang="ts">
  import { installApi, type InstallStatus } from '$lib/api';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { formatBytes } from '$lib/utils/format';

  interface Props {
    status: InstallStatus;
  }

  let { status }: Props = $props();
  let cancelling = $state(false);

  const progress = $derived(status.progress);
  const percent = $derived(
    progress && progress.total > 0 ? Math.min(100, Math.round((progress.done / progress.total) * 100)) : null,
  );

  async function cancel() {
    cancelling = true;
    try {
      await installApi.cancel(status.gameId);
    } catch (err) {
      notify('error', errorMessage(err));
    }
  }
</script>

<div class="card space-y-3 p-4">
  <div class="flex items-center justify-between gap-3">
    <div class="flex min-w-0 items-center gap-2.5">
      <Spinner size={16} />
      <div class="min-w-0">
        <p class="text-sm font-medium">{t(`install.phase.${progress?.phase ?? 'preparing'}`)}</p>
        {#if progress?.detail}
          <p class="truncate font-mono text-xs text-muted" title={progress.detail}>{progress.detail}</p>
        {/if}
      </div>
    </div>
    <button class="btn btn-sm btn-ghost" onclick={cancel} disabled={cancelling}>
      {cancelling ? t('install.cancelling') : t('common.cancel')}
    </button>
  </div>
  {#if percent !== null && progress}
    <div class="h-1.5 overflow-hidden rounded-full bg-line">
      <div class="h-full rounded-full bg-accent transition-[width]" style:width={`${percent}%`}></div>
    </div>
    <p class="text-xs text-muted">
      {percent} % · {formatBytes(progress.done, getLocale())} / {formatBytes(progress.total, getLocale())}
    </p>
  {:else if progress?.phase === 'installing' || progress?.phase === 'waiting_elevation' || progress?.phase === 'installing_interactive'}
    <p class="text-xs text-muted">{t(`install.phaseHelp.${progress.phase}`)}</p>
  {/if}
</div>
