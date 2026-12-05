<script lang="ts">
  import { onMount } from 'svelte';

  import { type Indexer, indexersApi, type IndexerTestResult } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import IndexerFormModal from '$lib/components/indexers/IndexerFormModal.svelte';
  import ProwlarrModal from '$lib/components/indexers/ProwlarrModal.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import Toggle from '$lib/components/Toggle.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  let indexers = $state<Indexer[] | null>(null);
  let error = $state<string | null>(null);
  let formOpen = $state(false);
  let editing = $state<Indexer | null>(null);
  let prowlarrOpen = $state(false);
  let toDelete = $state<Indexer | null>(null);
  let deleting = $state(false);
  let testing = $state<Record<number, boolean>>({});
  let results = $state<Record<number, IndexerTestResult>>({});

  async function load() {
    error = null;
    try {
      indexers = await indexersApi.list();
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
      results = { ...results, [indexer.id]: await indexersApi.test(indexer.id) };
    } catch (err) {
      results = { ...results, [indexer.id]: { ok: false, message: errorMessage(err), serverTitle: null } };
    } finally {
      testing = { ...testing, [indexer.id]: false };
    }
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

  function openForm(indexer: Indexer | null) {
    editing = indexer;
    formOpen = true;
  }

  onMount(load);
</script>

<div class="mx-auto max-w-6xl px-8 py-7">
  <PageHeader title={t('indexers.title')} subtitle={t('indexers.subtitle')}>
    {#snippet actions()}
      <button class="btn" onclick={() => (prowlarrOpen = true)}>
        <Icon name="refresh" size={16} />
        {t('prowlarr.sync')}
      </button>
      <button class="btn btn-primary" onclick={() => openForm(null)}>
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
      <button class="btn" onclick={() => (prowlarrOpen = true)}>{t('prowlarr.sync')}</button>
      <button class="btn btn-primary" onclick={() => openForm(null)}>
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
            <th class="px-4 py-3 font-semibold">{t('indexers.fields.url')}</th>
            <th class="px-4 py-3 font-semibold">{t('indexers.fields.categories')}</th>
            <th class="px-4 py-3 text-center font-semibold">{t('indexers.fields.priority')}</th>
            <th class="px-4 py-3 text-center font-semibold">{t('indexers.fields.enabled')}</th>
            <th class="px-4 py-3"></th>
          </tr>
        </thead>
        <tbody class="divide-y divide-line">
          {#each indexers as indexer (indexer.id)}
            {@const result = results[indexer.id]}
            <tr class={['align-top', !indexer.enabled && 'opacity-60']}>
              <td class="px-4 py-3">
                <div class="flex flex-wrap items-center gap-2 font-medium">
                  {indexer.name}
                  {#if indexer.source === 'prowlarr'}<span class="chip">Prowlarr</span>{/if}
                  {#if indexer.trusted}
                    <span class="chip border-success/40 text-success">
                      <Icon name="shieldCheck" size={12} />{t('indexers.trusted')}
                    </span>
                  {/if}
                </div>
                {#if result}
                  <p class={['mt-1 flex items-center gap-1 text-xs', result.ok ? 'text-success' : 'text-danger']}>
                    <Icon name={result.ok ? 'check' : 'alert'} size={12} />
                    {result.ok ? t('indexers.testOk', { server: result.serverTitle ?? 'Torznab' }) : result.message}
                  </p>
                {/if}
              </td>
              <td class="max-w-72 truncate px-4 py-3 font-mono text-xs text-muted" title={indexer.url}>
                {host(indexer.url)}
                {#if !indexer.hasApiKey}<span class="ml-1 text-warning" title={t('indexers.noKey')}>•</span>{/if}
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
                  <button class="btn btn-ghost btn-sm" onclick={() => openForm(indexer)} aria-label={t('common.edit')}>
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

<IndexerFormModal
  open={formOpen}
  indexer={editing}
  onclose={() => (formOpen = false)}
  onsaved={(saved) => {
    formOpen = false;
    notify('success', t('indexers.saved', { name: saved.name }));
    void load();
  }}
/>

<ProwlarrModal open={prowlarrOpen} onclose={() => (prowlarrOpen = false)} onsynced={() => void load()} />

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
