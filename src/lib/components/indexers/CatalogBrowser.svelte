<script lang="ts" module>
  /** What the user picked in the catalog. */
  export type CatalogChoice = { kind: 'definition'; id: string } | { kind: 'torznab' };
</script>

<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import { type DefinitionListing, definitionsApi, indexersApi } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { isIndexing, matchesDefinition, suggestedDefinitions, typeClass } from '$lib/utils/catalog';
  import { errorMessage } from '$lib/utils/errors';

  import SuggestedSites from './SuggestedSites.svelte';

  interface Props {
    onpick: (choice: CatalogChoice) => void;
    /** Identifiers to put forward (public game sites). */
    suggested?: readonly string[];
    /** Definitions already configured: marked as added. */
    added?: string[];
  }

  let { onpick, suggested = [], added = [] }: Props = $props();

  const LANGUAGES = [
    ['en', 'English'],
    ['fr', 'Français'],
    ['es', 'Español'],
    ['it', 'Italiano'],
    ['de', 'Deutsch'],
    ['ru', 'Русский'],
  ] as const;

  /** While the categories are read, the list is refreshed this often. */
  const INDEXING_REFRESH_MS = 4000;

  let listing = $state<DefinitionListing | null>(null);
  let loadError = $state<string | null>(null);
  let reloading = $state(false);
  let query = $state('');
  let gamesOnly = $state(true);
  let type = $state('');
  let language = $state('');
  let input = $state<HTMLInputElement | null>(null);

  async function load(refresh = false) {
    loadError = null;
    reloading = refresh;
    try {
      listing = refresh ? await definitionsApi.refresh() : await definitionsApi.list();
    } catch (err) {
      loadError = errorMessage(err);
    } finally {
      reloading = false;
    }
  }

  const filtered = $derived(
    (listing?.definitions ?? []).filter((definition) =>
      matchesDefinition(definition, { query, type, language, gamesOnly }),
    ),
  );
  const shown = $derived(filtered.slice(0, 300));
  const filtering = $derived(query.trim() !== '' || type !== '' || language !== '');
  const suggestions = $derived(
    filtering ? [] : suggestedDefinitions(listing?.definitions ?? [], suggested),
  );
  const indexing = $derived(isIndexing(listing));
  /** Torznab is offered at the bottom; a search for it also shows it in the list. */
  const torznabInList = $derived.by(() => {
    const text = query.trim().toLowerCase();
    return text.length >= 3 && ('torznab jackett prowlarr'.includes(text) || text.includes('torznab'));
  });

  function pickDefinition(id: string) {
    onpick({ kind: 'definition', id });
  }

  async function openFolder() {
    try {
      await indexersApi.openCustomDir();
    } catch (err) {
      notify('error', errorMessage(err));
    }
  }

  onMount(() => {
    void load();
    const unlisten = listen('definitions-indexed', () => void load());
    // The categories are read in the background: show the progress as it goes.
    const timer = setInterval(() => {
      if (isIndexing(listing)) {
        void definitionsApi
          .list()
          .then((fresh) => (listing = fresh))
          .catch(() => {});
      }
    }, INDEXING_REFRESH_MS);
    queueMicrotask(() => input?.focus());
    return () => {
      clearInterval(timer);
      void unlisten.then((stop) => stop());
    };
  });
</script>

{#snippet torznabCard()}
  <button
    type="button"
    class="flex w-full items-start gap-3 rounded-lg border border-line px-3 py-2.5 text-left hover:bg-hover"
    onclick={() => onpick({ kind: 'torznab' })}
  >
    <div class="min-w-0 flex-1">
      <div class="text-sm font-medium">{t('catalog.torznab')}</div>
      <div class="text-xs text-muted">{t('catalog.torznabHint')}</div>
    </div>
    <span class="chip">Torznab</span>
  </button>
{/snippet}

{#if loadError && !listing}
  <div class="space-y-3 py-6 text-center">
    <p class="text-sm text-danger">{loadError}</p>
    <p class="text-sm text-muted">{t('catalog.offlineHint')}</p>
    <div class="flex justify-center gap-2">
      <button class="btn btn-sm" onclick={() => load(true)}>{t('common.retry')}</button>
      <button class="btn btn-sm" onclick={() => onpick({ kind: 'torznab' })}>{t('catalog.torznab')}</button>
    </div>
  </div>
{:else if !listing}
  <div class="flex items-center justify-center gap-2 py-10 text-sm text-muted">
    <Spinner size={18} />
    {t('catalog.loading')}
  </div>
{:else}
  {#if listing.warning}
    <div class="mb-3 flex gap-2 rounded-lg border border-warning/40 bg-warning/10 px-3 py-2 text-sm">
      <Icon name="alert" size={16} class="mt-0.5 shrink-0 text-warning" />
      <span>{t('catalog.stale')}</span>
    </div>
  {/if}

  <div class="mb-3 flex flex-wrap items-center gap-2">
    <input
      bind:this={input}
      class="input min-w-56 flex-1"
      type="search"
      bind:value={query}
      placeholder={t('catalog.search', { count: listing.definitions.length })}
      aria-label={t('catalog.searchLabel')}
    />
    <select class="input w-40" bind:value={type} aria-label={t('catalog.type')}>
      <option value="">{t('catalog.allTypes')}</option>
      <option value="public">{t('catalog.types.public')}</option>
      <option value="semi-private">{t('catalog.types.semi-private')}</option>
      <option value="private">{t('catalog.types.private')}</option>
    </select>
    <select class="input w-36" bind:value={language} aria-label={t('catalog.language')}>
      <option value="">{t('catalog.allLanguages')}</option>
      {#each LANGUAGES as [code, label] (code)}
        <option value={code}>{label}</option>
      {/each}
    </select>
    <label class="flex items-center gap-2 text-sm" title={t('catalog.gamesOnlyHint')}>
      <input type="checkbox" bind:checked={gamesOnly} />
      {t('catalog.gamesOnly')}
    </label>
  </div>

  <div class="max-h-[52vh] space-y-4 overflow-y-auto pr-1">
    {#if suggestions.length > 0}
      <div>
        <p class="label">{t('catalog.suggested')}</p>
        <SuggestedSites definitions={suggestions} {added} compact onpick={pickDefinition} />
      </div>
    {/if}

    <div>
      <p class="label">{t('catalog.allSites', { count: filtered.length })}</p>
      {#if indexing && gamesOnly}
        <p class="mb-2 flex items-center gap-2 text-xs text-muted">
          <Spinner size={12} />
          {t('catalog.indexing', { done: listing.gamesIndexed, total: listing.definitions.length })}
        </p>
      {/if}
      <div class="space-y-1">
        {#if torznabInList}
          {@render torznabCard()}
        {/if}
        {#each shown as definition (definition.id)}
          {@const isAdded = added.includes(definition.id)}
          <button
            type="button"
            class="flex w-full items-start gap-3 rounded-lg px-3 py-2.5 text-left hover:bg-hover"
            onclick={() => pickDefinition(definition.id)}
          >
            <div class="min-w-0 flex-1">
              <div class="truncate text-sm font-medium">{definition.name}</div>
              {#if definition.description}
                <div class="line-clamp-2 text-xs text-muted">{definition.description}</div>
              {/if}
            </div>
            <div class="flex shrink-0 flex-wrap justify-end gap-1">
              {#if isAdded}<span class="chip border-success/40 text-success">{t('catalog.added')}</span>{/if}
              {#if definition.custom}<span class="chip">{t('catalog.custom')}</span>{/if}
              {#if definition.games}<span class="chip border-accent/40 text-accent">{t('catalog.games')}</span>{/if}
              {#if definition.language}<span class="chip">{definition.language}</span>{/if}
              <span class={['chip', typeClass(definition.type)]}>{t(`catalog.types.${definition.type}`)}</span>
            </div>
          </button>
        {:else}
          {#if !torznabInList}
            <p class="py-6 text-center text-sm text-muted">{t('catalog.noMatch')}</p>
          {/if}
        {/each}
        {#if filtered.length > shown.length}
          <p class="py-2 text-center text-xs text-subtle">
            {t('catalog.more', { count: filtered.length - shown.length })}
          </p>
        {/if}
      </div>
    </div>
  </div>

  <div class="mt-4 border-t border-line pt-3">
    <p class="label">{t('catalog.otherWays')}</p>
    <div class="grid gap-2 sm:grid-cols-2">
      {@render torznabCard()}
      <div class="rounded-lg border border-line px-3 py-2.5 text-sm">
        <div class="font-medium">{t('catalog.customTitle')}</div>
        <p class="mt-0.5 text-xs text-muted">{t('catalog.customHint')}</p>
        <p class="mt-1 truncate font-mono text-xs text-subtle" title={listing.customDir}>{listing.customDir}</p>
        <div class="mt-2 flex gap-2">
          <button class="btn btn-sm" onclick={openFolder}>
            <Icon name="folder" size={14} />
            {t('catalog.openFolder')}
          </button>
          <button class="btn btn-sm" onclick={() => load(true)} disabled={reloading}>
            {#if reloading}<Spinner size={13} />{:else}<Icon name="refresh" size={14} />{/if}
            {t('catalog.reload')}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
