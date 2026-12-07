<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import { type Indexer, indexersApi, type IndexerStatus, type IndexerTestResult } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import type { CatalogChoice } from '$lib/components/indexers/CatalogBrowser.svelte';
  import CatalogModal from '$lib/components/indexers/CatalogModal.svelte';
  import IndexerFormModal from '$lib/components/indexers/IndexerFormModal.svelte';
  import SiteFormModal from '$lib/components/indexers/SiteFormModal.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import Toggle from '$lib/components/Toggle.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { configuredDefinitions } from '$lib/utils/catalog';
  import { errorMessage, translateError } from '$lib/utils/errors';
  import { SUGGESTED_SITES } from '$lib/utils/setup';

  let indexers = $state<Indexer[] | null>(null);
  let statuses = $state<Record<string, IndexerStatus>>({});
  let error = $state<string | null>(null);
  let catalogOpen = $state(false);
  let torznabOpen = $state(false);
  let siteOpen = $state(false);
  let editing = $state<Indexer | null>(null);
  let siteDefinition = $state<string | null>(null);
  let toDelete = $state<Indexer | null>(null);
  let deleting = $state(false);
  let testing = $state<Record<number, boolean>>({});
  let results = $state<Record<number, IndexerTestResult>>({});

  async function load() {
    error = null;
    try {
      const [list, status] = await Promise.all([indexersApi.list(), indexersApi.status()]);
      indexers = list;
      statuses = status;
    } catch (err) {
      error = errorMessage(err);
    }
  }

  function host(url: string): string {
    try {
      const parsed = new URL(url);
      return `${parsed.host}${parsed.pathname.length > 1 ? parsed.pathname : ''}`;
    } catch {
      return url;
    }
  }

  function address(indexer: Indexer): string {
    if (indexer.kind === 'cardigann') {
      return indexer.url ? `${indexer.definitionId} · ${host(indexer.url)}` : (indexer.definitionId ?? '');
    }
    return host(indexer.url);
  }

  function pausedUntil(indexer: Indexer): string | null {
    const status = statuses[String(indexer.id)];
    if (!status?.pausedUntil || status.pausedUntil <= Date.now()) return null;
    return new Date(status.pausedUntil).toLocaleTimeString(getLocale(), { hour: '2-digit', minute: '2-digit' });
  }

  async function toggle(indexer: Indexer, enabled: boolean) {
    try {
      const updated = await indexersApi.setEnabled(indexer.id, enabled);
      indexers = (indexers ?? []).map((item) => (item.id === updated.id ? updated : item));
    } catch (err) {
      notify('error', errorMessage(err));
    }
  }

  async function test(indexer: Indexer) {
    testing = { ...testing, [indexer.id]: true };
    try {
      const result = await indexersApi.test(indexer.id);
      results = { ...results, [indexer.id]: result };
      if (result.ok) statuses = await indexersApi.status();
    } catch (err) {
      results = {
        ...results,
        [indexer.id]: { ok: false, message: errorMessage(err), code: null, detail: null, serverTitle: null, results: null },
      };
    } finally {
      testing = { ...testing, [indexer.id]: false };
    }
  }

  async function resume(indexer: Indexer) {
    try {
      await indexersApi.resume(indexer.id);
      statuses = await indexersApi.status();
    } catch (err) {
      notify('error', errorMessage(err));
    }
  }

  function testMessage(indexer: Indexer, result: IndexerTestResult): string {
    if (!result.ok) return translateError(result.code, result.message ?? '', result.detail);
    if (indexer.kind === 'cardigann') return t('catalog.testOk', { count: result.results ?? 0 });
    return t('indexers.testOk', { server: result.serverTitle ?? 'Torznab' });
  }

  async function confirmDelete() {
    if (!toDelete) return;
    deleting = true;
    try {
      await indexersApi.remove(toDelete.id);
      notify('success', t('indexers.deleted', { name: toDelete.name }));
      toDelete = null;
      await load();
    } catch (err) {
      notify('error', errorMessage(err));
    } finally {
      deleting = false;
    }
  }

  function pick(choice: CatalogChoice) {
    catalogOpen = false;
    editing = null;
    if (choice.kind === 'torznab') {
      torznabOpen = true;
    } else {
      siteDefinition = choice.id;
      siteOpen = true;
    }
  }

  function edit(indexer: Indexer) {
    editing = indexer;
    if (indexer.kind === 'cardigann') {
      siteDefinition = indexer.definitionId;
      siteOpen = true;
    } else {
      torznabOpen = true;
    }
  }

  function saved(indexer: Indexer) {
    torznabOpen = false;
    siteOpen = false;
    notify('success', t('indexers.saved', { name: indexer.name }));
    void load();
  }

  onMount(() => {
    void load();
    const unlisten = listen('indexers-changed', () => void load());
    return () => {
      void unlisten.then((stop) => stop());
    };
  });
</script>

<div class="mx-auto max-w-6xl px-8 py-7">
  <PageHeader title={t('indexers.title')} subtitle={t('indexers.subtitle')}>
    {#snippet actions()}
      <button class="btn btn-primary" onclick={() => (catalogOpen = true)}>
        <Icon name="plus" size={16} />
        {t('indexers.add')}
      </button>
    {/snippet}
  </PageHeader>

  {#if error}
    <EmptyState icon="alert" title={t('errors.generic')} description={error}>
      <button class="btn" onclick={load}>{t('common.retry')}</button>
    </EmptyState>
  {:else if indexers === null}
    <div class="flex justify-center py-20"><Spinner size={26} /></div>
  {:else if indexers.length === 0}
    <EmptyState icon="indexers" title={t('indexers.empty')} description={t('indexers.emptyHint')}>
      <button class="btn btn-primary" onclick={() => (catalogOpen = true)}>
        <Icon name="plus" size={16} />
        {t('indexers.add')}
      </button>
    </EmptyState>
  {:else}
    <div class="card overflow-hidden">
      <table class="w-full text-sm">
        <thead class="border-b border-line text-left text-[11px] tracking-wide text-subtle uppercase">
          <tr>
            <th class="px-4 py-3 font-semibold">{t('indexers.fields.name')}</th>
            <th class="px-4 py-3 font-semibold">{t('indexers.fields.address')}</th>
            <th class="px-4 py-3 font-semibold">{t('indexers.fields.categories')}</th>
            <th class="px-4 py-3 text-center font-semibold">{t('indexers.fields.priority')}</th>
            <th class="px-4 py-3 text-center font-semibold">{t('indexers.fields.enabled')}</th>
            <th class="px-4 py-3"></th>
          </tr>
        </thead>
        <tbody class="divide-y divide-line">
          {#each indexers as indexer (indexer.id)}
            {@const result = results[indexer.id]}
            {@const paused = pausedUntil(indexer)}
            <tr class={['align-top', !indexer.enabled && 'opacity-60']}>
              <td class="px-4 py-3">
                <div class="flex flex-wrap items-center gap-2 font-medium">
                  {indexer.name}
                  {#if indexer.source === 'prowlarr'}<span class="chip">Prowlarr</span>{/if}
                  {#if indexer.source === 'custom'}<span class="chip">{t('catalog.custom')}</span>{/if}
                  {#if indexer.kind === 'torznab'}<span class="chip">Torznab</span>{/if}
                  {#if indexer.private}
                    <span class="chip border-danger/40 text-danger" title={t('indexers.privateHint')}>
                      {t('indexers.private')}
                    </span>
                  {/if}
                  {#if indexer.trusted}
                    <span class="chip border-success/40 text-success">
                      <Icon name="shieldCheck" size={12} />{t('indexers.trusted')}
                    </span>
                  {/if}
                </div>
                {#if paused}
                  <p
                    class="mt-1 flex items-center gap-2 text-xs text-warning"
                    title={statuses[String(indexer.id)]?.lastError}
                  >
                    <Icon name="pause" size={12} />
                    {t('indexers.paused', { time: paused, count: statuses[String(indexer.id)]?.failures ?? 0 })}
                    <button class="text-accent hover:underline" onclick={() => resume(indexer)}>
                      {t('indexers.resume')}
                    </button>
                  </p>
                {/if}
                {#if result}
                  <p class={['mt-1 flex items-center gap-1 text-xs', result.ok ? 'text-success' : 'text-danger']}>
                    <Icon name={result.ok ? 'check' : 'alert'} size={12} />
                    {testMessage(indexer, result)}
                  </p>
                {/if}
              </td>
              <td class="max-w-72 truncate px-4 py-3 font-mono text-xs text-muted" title={indexer.url}>
                {address(indexer)}
                {#if indexer.kind === 'torznab' && !indexer.hasApiKey}
                  <span class="ml-1 text-warning" title={t('indexers.noKey')}>•</span>
                {/if}
              </td>
              <td class="px-4 py-3 font-mono text-xs text-muted">{indexer.categories.join(', ')}</td>
              <td class="px-4 py-3 text-center tabular-nums">{indexer.priority}</td>
              <td class="px-4 py-3 text-center">
                <Toggle
                  checked={indexer.enabled}
                  label={t('indexers.fields.enabled')}
                  onchange={(value) => toggle(indexer, value)}
                />
              </td>
              <td class="px-4 py-3">
                <div class="flex justify-end gap-1">
                  <button class="btn btn-sm" onclick={() => test(indexer)} disabled={testing[indexer.id]}>
                    {#if testing[indexer.id]}<Spinner size={13} />{:else}<Icon name="flask" size={14} />{/if}
                    {t('common.test')}
                  </button>
                  <button class="btn btn-ghost btn-sm" onclick={() => edit(indexer)} aria-label={t('common.edit')}>
                    <Icon name="settings" size={14} />
                  </button>
                  <button
                    class="btn btn-ghost btn-sm text-danger"
                    onclick={() => (toDelete = indexer)}
                    aria-label={t('common.delete')}
                  >
                    <Icon name="trash" size={14} />
                  </button>
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>

<CatalogModal
  open={catalogOpen}
  onclose={() => (catalogOpen = false)}
  onpick={pick}
  suggested={SUGGESTED_SITES}
  added={configuredDefinitions(indexers ?? [])}
/>

<IndexerFormModal open={torznabOpen} indexer={editing} onclose={() => (torznabOpen = false)} onsaved={saved} />

<SiteFormModal
  open={siteOpen}
  definitionId={siteDefinition}
  indexer={editing}
  onclose={() => (siteOpen = false)}
  onsaved={saved}
/>

<ConfirmDialog
  open={toDelete !== null}
  title={t('indexers.deleteTitle')}
  message={t('indexers.deleteMessage', { name: toDelete?.name ?? '' })}
  confirmLabel={t('common.delete')}
  danger
  busy={deleting}
  onconfirm={confirmDelete}
  oncancel={() => (toDelete = null)}
/>
