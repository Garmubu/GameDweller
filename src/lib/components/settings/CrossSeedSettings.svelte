<script lang="ts">
  import { onMount } from 'svelte';

  import {
    type ClientKind,
    clientApi,
    crossSeedApi,
    type CrossSeedSettings,
    type Indexer,
    indexersApi,
  } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Toggle from '$lib/components/Toggle.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { appState, saveSettingsWithNotice } from '$lib/stores/settings.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';

  let indexers = $state<Indexer[]>([]);
  let clientKind = $state<ClientKind | null>(null);
  /** Cross-seeds still there when the option is turned off. */
  let leftOver = $state(0);
  let removing = $state(false);

  const options = $derived(appState.settings.crossSeed);
  const enabledIndexers = $derived(indexers.filter((indexer) => indexer.enabled));
  const blocked = $derived(
    appState.settings.afterInstall !== 'keep'
      ? t('crossSeed.needsKeep')
      : clientKind === 'utorrent'
        ? t('crossSeed.unsupportedClient')
        : null,
  );

  onMount(async () => {
    try {
      const [list, client] = await Promise.all([indexersApi.list(), clientApi.get()]);
      indexers = list;
      clientKind = client.configured ? client.kind : null;
    } catch (error) {
      notifyError(error);
    }
  });

  function change(patch: Partial<CrossSeedSettings>) {
    return saveSettingsWithNotice({ crossSeed: { ...options, ...patch } });
  }

  async function toggle(enabled: boolean) {
    if (!(await change({ enabled })) || enabled) return;
    try {
      leftOver = await crossSeedApi.count();
    } catch (error) {
      notifyError(error);
    }
  }

  function tick(id: number, ticked: boolean) {
    const others = options.indexers.filter((other) => other !== id);
    void change({ indexers: ticked ? [...others, id] : others });
  }

  function tickPrivate() {
    const ids = enabledIndexers.filter((indexer) => indexer.private).map((indexer) => indexer.id);
    void change({ indexers: [...new Set([...options.indexers, ...ids])] });
  }

  async function removeAll() {
    removing = true;
    try {
      const count = await crossSeedApi.removeAll();
      notify('success', t('crossSeed.removedAll', { count }));
    } catch (error) {
      notifyError(error);
    } finally {
      removing = false;
      leftOver = 0;
    }
  }
</script>

<section class="card space-y-4 p-6">
  <div class="flex items-start justify-between gap-4">
    <div>
      <h2 class="text-base font-semibold">{t('crossSeed.title')}</h2>
      <p class="mt-1 text-sm text-muted">{t('crossSeed.description')}</p>
      {#if blocked}<p class="mt-2 text-sm text-warning">{blocked}</p>{/if}
    </div>
    <Toggle
      checked={options.enabled}
      label={t('crossSeed.enable')}
      disabled={blocked !== null && !options.enabled}
      onchange={toggle}
    />
  </div>

  {#if options.enabled}
    <div>
      <div class="flex items-center justify-between gap-3">
        <h3 class="label mb-0">{t('crossSeed.indexers')}</h3>
        {#if enabledIndexers.some((indexer) => indexer.private)}
          <button type="button" class="btn btn-sm" onclick={tickPrivate}>{t('crossSeed.tickPrivate')}</button>
        {/if}
      </div>
      {#if enabledIndexers.length === 0}
        <p class="mt-2 text-sm text-muted">{t('crossSeed.noIndexers')}</p>
      {:else}
        <ul class="mt-2 grid gap-1 sm:grid-cols-2">
          {#each enabledIndexers as indexer (indexer.id)}
            <li>
              <label class="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={options.indexers.includes(indexer.id)}
                  onchange={(event) => tick(indexer.id, event.currentTarget.checked)}
                />
                <span>{indexer.name}</span>
                {#if indexer.private}<span class="chip">{t('crossSeed.private')}</span>{/if}
              </label>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
    <label class="flex items-start gap-2 text-sm">
      <input
        type="checkbox"
        class="mt-0.5"
        checked={options.backfill}
        onchange={(event) => change({ backfill: event.currentTarget.checked })}
      />
      <span>
        {t('crossSeed.backfill')}
        <span class="block text-xs text-subtle">{t('crossSeed.backfillHelp')}</span>
      </span>
    </label>
  {/if}
</section>

<ConfirmDialog
  open={leftOver > 0}
  title={t('crossSeed.removeTitle')}
  message={t('crossSeed.removeMessage', { count: leftOver })}
  confirmLabel={t('crossSeed.removeConfirm')}
  busy={removing}
  onconfirm={removeAll}
  oncancel={() => (leftOver = 0)}
/>
