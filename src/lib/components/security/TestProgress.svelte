<script lang="ts">
  import { onMount } from 'svelte';

  import { testsApi, type TestStatus } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { formatDuration } from '$lib/utils/format';

  interface Props {
    status: TestStatus;
  }

  let { status }: Props = $props();
  let now = $state(Date.now());
  let cancelling = $state(false);

  onMount(() => {
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  const remaining = $derived(
    status.phaseEndsAt !== null ? Math.max(0, Math.round((status.phaseEndsAt - now) / 1000)) : null,
  );
  const elapsed = $derived(Math.max(0, Math.round((now - status.phaseStartedAt) / 1000)));

  async function cancel() {
    cancelling = true;
    try {
      await testsApi.cancel(status.reportId);
    } catch (err) {
      notify('error', errorMessage(err));
      cancelling = false;
    }
  }
</script>

<div class="card space-y-2 p-4">
  <div class="flex items-center justify-between gap-3">
    <div class="flex min-w-0 items-center gap-2.5">
      {#if status.phase === 'queued'}
        <Icon name="clock" size={16} class="text-muted" />
      {:else}
        <Spinner size={16} />
      {/if}
      <div class="min-w-0">
        <p class="text-sm font-medium">
          {t('security.kind.sandbox')} — {t(`test.phase.${status.phase}`)}
        </p>
        <p class="text-xs text-muted">
          {#if remaining !== null}
            {t('test.remaining', { duration: formatDuration(remaining) })}
          {:else if status.phase !== 'queued'}
            {formatDuration(elapsed)}
          {/if}
        </p>
      </div>
    </div>
    <button class="btn btn-sm btn-ghost" onclick={cancel} disabled={cancelling}>
      {cancelling ? t('install.cancelling') : t('common.cancel')}
    </button>
  </div>
  {#if status.phase === 'elevation'}
    <p class="rounded-lg bg-accent/10 px-3 py-2 text-xs text-accent-strong">{t('test.elevationHelp')}</p>
  {:else if status.phase === 'installing'}
    <p class="text-xs text-muted">{t('test.installingHelp')}</p>
  {/if}
</div>
