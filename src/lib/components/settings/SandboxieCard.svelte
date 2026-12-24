<script lang="ts">
  import { onMount } from 'svelte';

  import { sandboxApi, type SandboxieView } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import Icon from '$lib/components/Icon.svelte';
  import LoadingState from '$lib/components/LoadingState.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  let view = $state<SandboxieView | null>(null);
  let loadError = $state<string | null>(null);
  let installing = $state(false);
  let refreshing = $state(false);

  async function load() {
    refreshing = true;
    try {
      view = await sandboxApi.status();
      loadError = null;
    } catch (err) {
      loadError = errorMessage(err);
    } finally {
      refreshing = false;
    }
  }

  async function install() {
    const done = view?.outdated ? 'updated' : 'installed';
    installing = true;
    try {
      view = await sandboxApi.install();
      notify('success', t(`settings.security.sandboxie.${done}`));
    } catch (err) {
      notifyError(err, { durationMs: 0 });
      await load();
    } finally {
      installing = false;
    }
  }

  onMount(() => {
    void load();
    return onEvent('sandboxie-changed', () => void load());
  });

  const status = $derived(view?.status ?? null);
  const busy = $derived(installing || view?.installing === true);
</script>

{#snippet installButton(action: 'install' | 'update', version: string)}
  <button class="btn btn-primary" onclick={install} disabled={busy}>
    {#if busy}<Spinner size={15} class="text-accent-fg" />{:else}<Icon name="shield" size={16} />{/if}
    {t(`settings.security.sandboxie.${busy ? 'installing' : action}`, { version })}
  </button>
{/snippet}

<section class="card space-y-4 p-6">
  <div class="flex items-start justify-between gap-4">
    <div>
      <h2 class="font-semibold">{t('settings.security.sandboxie.title')}</h2>
      <p class="mt-1 text-sm text-muted">{t('settings.security.sandboxie.description')}</p>
    </div>
    <button class="btn btn-sm btn-ghost" onclick={load} disabled={refreshing} title={t('common.retry')}>
      {#if refreshing}<Spinner size={14} />{:else}<Icon name="refresh" size={15} />{/if}
    </button>
  </div>

  {#if loadError || !status}
    <LoadingState error={loadError} />
  {:else if status.installed}
    <dl class="grid grid-cols-[9rem_1fr] gap-x-4 gap-y-2 text-sm">
      <dt class="text-muted">{t('settings.security.sandboxie.state')}</dt>
      <dd class="flex items-center gap-2">
        <span
          class={[
            'inline-block h-2 w-2 rounded-full',
            status.service === 'running' ? 'bg-success' : 'bg-warning',
          ]}
        ></span>
        {t(`settings.security.sandboxie.service.${status.service}`)}
      </dd>
      <dt class="text-muted">{t('settings.security.sandboxie.edition')}</dt>
      <dd>
        Sandboxie {status.edition === 'plus' ? 'Plus' : 'Classic'}
        {#if status.version}<span class="text-muted">{status.version}</span>{/if}
      </dd>
      {#if status.root}
        <dt class="text-muted">{t('settings.security.sandboxie.folder')}</dt>
        <dd class="font-mono text-xs break-all">{status.root}</dd>
      {/if}
    </dl>
    {#if status.service !== 'running'}
      <p class="rounded-lg bg-warning/10 px-3 py-2 text-sm text-warning">
        {t('settings.security.sandboxie.serviceHelp')}
      </p>
    {/if}
    {#if view?.outdated && view.bundled}
      <div class="space-y-3 text-sm">
        <p class="text-muted">{t('settings.security.sandboxie.updateHelp', { version: view.bundled.version })}</p>
        {@render installButton('update', view.bundled.version)}
      </div>
    {/if}
  {:else}
    <div class="space-y-3 text-sm">
      <p class="flex items-center gap-2 text-warning">
        <Icon name="alert" size={15} />
        {t('settings.security.sandboxie.notInstalled')}
      </p>
      {#if view?.bundled}
        <p class="text-muted">
          {t('settings.security.sandboxie.installHelp', { version: view.bundled.version })}
        </p>
        {@render installButton('install', view.bundled.version)}
      {:else}
        <p class="text-muted">{t('settings.security.sandboxie.bundledMissing')}</p>
      {/if}
    </div>
  {/if}

  <div class="space-y-1 border-t border-line pt-4 text-xs text-muted">
    <p class="font-medium text-fg/80">{t('settings.security.sandboxie.limitsTitle')}</p>
    <p>{t('settings.security.sandboxie.limitVm')}</p>
    <p>{t('settings.security.sandboxie.limitDetection')}</p>
  </div>
</section>
