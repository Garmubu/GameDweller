<script lang="ts">
  import { onMount } from 'svelte';

  import { type Indexer, indexersApi, type IndexerStatus, type IndexerTestResult } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { configuredDefinitions, failedTest, indexerDetail, testSentence } from '$lib/utils/catalog';
  import { errorMessage } from '$lib/utils/errors';

  import IndexerDialogs from './IndexerDialogs.svelte';

  interface Props {
    /** The button that adds an indexer is under the list (assistant) rather than in the
     * header of the page. */
    embedded?: boolean;
  }

  let { embedded = false }: Props = $props();

  let indexers = $state<Indexer[] | null>(null);
  let statuses = $state<Record<string, IndexerStatus>>({});
  let error = $state<string | null>(null);
  let dialogs = $state<ReturnType<typeof IndexerDialogs> | null>(null);
  let toDelete = $state<Indexer | null>(null);
  let deleting = $state(false);
  let testing = $state<Record<number, boolean>>({});
  let results = $state<Record<number, IndexerTestResult>>({});

  /** Opens the catalog of sites. */
  export function add() {
    dialogs?.openCatalog();
  }

  async function load() {
    error = null;
    try {
      [indexers, statuses] = await Promise.all([indexersApi.list(), indexersApi.status()]);
    } catch (err) {
      error = errorMessage(err);
    }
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
      notifyError(err);
    }
  }

  async function test(indexer: Indexer) {
    testing = { ...testing, [indexer.id]: true };
    let result: IndexerTestResult;
    try {
      result = await indexersApi.test(indexer.id);
      if (result.ok) statuses = await indexersApi.status();
    } catch (err) {
      result = failedTest(err);
    }
    results = { ...results, [indexer.id]: result };
    testing = { ...testing, [indexer.id]: false };
    if (!result.ok) notify('error', testSentence(indexer.kind, result));
  }

  async function resume(indexer: Indexer) {
    try {
      await indexersApi.resume(indexer.id);
      statuses = await indexersApi.status();
    } catch (err) {
      notifyError(err);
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
      notifyError(err);
    } finally {
      deleting = false;
    }
  }

  function saved(indexer: Indexer) {
    notify('success', t('indexers.saved', { name: indexer.name }));
    results = Object.fromEntries(Object.entries(results).filter(([id]) => Number(id) !== indexer.id));
    void load();
  }

  onMount(() => {
    void load();
    return onEvent('indexers-changed', () => void load());
  });
</script>

{#snippet addButton()}
  <button class="btn btn-primary" onclick={add}>
    <Icon name="plus" size={16} />
    {t('indexers.add')}
  </button>
{/snippet}

{#if error}
  <EmptyState icon="alert" title={t('errors.generic')} description={error}>
    <button class="btn" onclick={load}>{t('common.retry')}</button>
  </EmptyState>
{:else if indexers === null}
  <div class="flex justify-center py-10"><Spinner size={26} /></div>
{:else if indexers.length === 0}
  <EmptyState icon="globe" title={t('indexers.empty')} description={t('indexers.emptyHint')}>
    {@render addButton()}
  </EmptyState>
{:else}
  <ul class="flex flex-col gap-2.5">
    {#each indexers as indexer (indexer.id)}
      {@const result = results[indexer.id]}
      {@const paused = pausedUntil(indexer)}
      <li class="card flex items-center gap-4 px-4 py-3">
        <input
          type="checkbox"
          checked={indexer.enabled}
          title={t('indexers.enabled')}
          aria-label={indexer.name}
          onchange={(event) => toggle(indexer, event.currentTarget.checked)}
        />
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2 text-sm font-semibold">
            <span class="truncate">{indexer.name}</span>
            {#if indexer.private}
              <span class="tag tag-danger" title={t('indexers.privateHint')}>{t('indexers.private')}</span>
            {/if}
            {#if indexer.trusted}
              <span class="tag tag-success" title={t('indexers.fields.trustedHelp')}>{t('indexers.trusted')}</span>
            {/if}
          </div>
          <div class="mt-1 truncate text-xs text-muted" title={indexer.url}>{indexerDetail(indexer)}</div>
        </div>
        {#if paused}
          <span class="tag tag-warning" title={statuses[String(indexer.id)]?.lastError}>
            {t('indexers.paused', { time: paused, count: statuses[String(indexer.id)]?.failures ?? 0 })}
          </span>
          <button class="btn btn-ghost btn-sm" onclick={() => resume(indexer)}>{t('indexers.resume')}</button>
        {/if}
        <span class="shrink-0 text-sm" role="status">
          {#if testing[indexer.id]}
            <Spinner size={16} />
          {:else if result}
            <span
              class={result.ok ? 'text-success' : 'text-danger'}
              title={testSentence(indexer.kind, result)}
            >
              {result.ok ? `✓ ${t('indexers.reachable')}` : t('indexers.failed')}
            </span>
          {/if}
        </span>
        <button class="btn btn-sm" onclick={() => test(indexer)} disabled={testing[indexer.id]}>
          {t('common.test')}
        </button>
        <button class="btn btn-sm" onclick={() => dialogs?.edit(indexer)}>{t('common.edit')}</button>
        <button
          class="btn btn-ghost btn-sm text-muted hover:text-danger"
          onclick={() => (toDelete = indexer)}
          aria-label={t('common.delete')}
          title={t('common.delete')}
        >
          <Icon name="trash" size={15} />
        </button>
      </li>
    {/each}
  </ul>
  {#if embedded}
    <div class="mt-3">{@render addButton()}</div>
  {/if}
{/if}

<IndexerDialogs bind:this={dialogs} added={configuredDefinitions(indexers ?? [])} onsaved={saved} />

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
