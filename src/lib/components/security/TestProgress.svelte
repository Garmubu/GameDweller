<script lang="ts">
  import { onMount } from 'svelte';

  import { testsApi, type TestStatus } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';
  import { formatDuration } from '$lib/utils/format';

  interface Props {
    status: TestStatus;
  }

  let { status }: Props = $props();
  let now = $state(Date.now());
  let cancelling = $state(false);
  let finishing = $state(false);
  let confirmFinish = $state(false);

  onMount(() => {
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  const remaining = $derived(
    status.phaseEndsAt !== null ? Math.max(0, Math.round((status.phaseEndsAt - now) / 1000)) : null,
  );
  const elapsed = $derived(Math.max(0, Math.round((now - status.phaseStartedAt) / 1000)));
  const canFinish = $derived(
    (status.phase === 'installing' || status.phase === 'running') && !status.finishRequested,
  );

  async function cancel() {
    cancelling = true;
    try {
      await testsApi.cancel(status.reportId);
    } catch (err) {
      notifyError(err);
      cancelling = false;
    }
  }

  function askFinish() {
    if (status.phase === 'installing') {
      confirmFinish = true;
    } else {
      void finish();
    }
  }

  async function finish() {
    confirmFinish = false;
    finishing = true;
    try {
      await testsApi.finishNow(status.reportId);
    } catch (err) {
      notifyError(err);
    } finally {
      finishing = false;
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
          {#if status.network === 'filter'}<span class="chip ml-1">{t('test.filter.mode.filter')}</span>{/if}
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
    <div class="flex shrink-0 gap-2">
      {#if canFinish}
        <button class="btn btn-sm" onclick={askFinish} disabled={finishing}>{t('test.finishNow')}</button>
      {/if}
      <button class="btn btn-sm btn-ghost" onclick={cancel} disabled={cancelling}>
        {cancelling ? t('install.cancelling') : t('common.cancel')}
      </button>
    </div>
  </div>
  {#if status.finishRequested}
    <p class="text-xs text-muted">{t('test.finishing')}</p>
  {:else if status.phase === 'elevation'}
    <p class="rounded-lg bg-accent/10 px-3 py-2 text-xs text-accent-strong">{t('test.elevationHelp')}</p>
  {:else if status.phase === 'installing'}
    <p class="text-xs text-muted">{t('test.installingHelp')}</p>
  {/if}
  {#if canFinish}
    <p class="text-xs text-subtle">{t('test.finishHelp')}</p>
  {/if}
</div>

<ConfirmDialog
  open={confirmFinish}
  title={t('test.finishNowTitle')}
  message={t('test.finishDuringInstall')}
  confirmLabel={t('test.finishNow')}
  onconfirm={finish}
  oncancel={() => (confirmFinish = false)}
/>
