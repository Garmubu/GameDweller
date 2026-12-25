<script lang="ts" module>
  /** What the user picked in the catalog. */
  export type CatalogChoice = { kind: 'definition'; id: string } | { kind: 'torznab' };
</script>

<script lang="ts">
  import { onMount, type Snippet } from 'svelte';

  import { type DefinitionListing, definitionsApi, indexersApi } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';
  import { isIndexing, matchesDefinition } from '$lib/utils/catalog';
  import { errorMessage } from '$lib/utils/errors';

  import DefinitionChips from './DefinitionChips.svelte';

  interface Props {
    onpick: (choice: CatalogChoice) => void;
    /** Definitions already configured: marked as added. */
    added: string[];
  }

  let { onpick, added }: Props = $props();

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
  const indexing = $derived(isIndexing(listing));
  /** Torznab comes first, unless the filters are about the sites of the catalog. */
  const torznabShown = $derived.by(() => {
    if (type !== '' || language !== '') return false;
    const text = query.trim().toLowerCase();
    return text === '' || 'torznab jackett prowlarr'.includes(text) || text.includes('torznab');
  });

  async function openFolder() {
    try {
      await indexersApi.openCustomDir();
    } catch (err) {
      notifyError(err);
    }
  }

  onMount(() => {
    void load();
    const unlisten = onEvent('definitions-indexed', () => void load());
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
      unlisten();
    };
  });
</script>

{#snippet row(name: string, description: string, tags: Snippet, pick: () => void)}
  <button
    type="button"
    class="flex w-full items-center gap-3 border-b border-line px-3.5 py-2.5 text-left last:border-b-0 hover:bg-elevated"
    onclick={pick}
  >
    <span class="min-w-0 flex-1">
      <span class="block truncate text-sm font-semibold">{name}</span>
      <span class="block truncate text-xs text-muted">{description}</span>
    </span>
    <span class="flex shrink-0 gap-2">{@render tags()}</span>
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
    <p class="callout callout-warning mb-4">{t('catalog.stale')}</p>
  {/if}

  <div class="mb-3 flex flex-wrap items-center gap-2.5">
    <input
      bind:this={input}
      class="input min-w-56 flex-1"
      type="search"
      bind:value={query}
      placeholder={t('catalog.search', { count: listing.definitions.length })}
      aria-label={t('catalog.searchLabel')}
    />
    <select class="input w-44" bind:value={type} aria-label={t('catalog.type')}>
      <option value="">{t('catalog.allTypes')}</option>
      <option value="public">{t('catalog.types.public')}</option>
      <option value="semi-private">{t('catalog.types.semi-private')}</option>
      <option value="private">{t('catalog.types.private')}</option>
    </select>
    <select class="input w-48" bind:value={language} aria-label={t('catalog.language')}>
      <option value="">{t('catalog.allLanguages')}</option>
      {#each LANGUAGES as [code, label] (code)}
        <option value={code}>{label}</option>
      {/each}
    </select>
    <select
      class="input w-44"
      bind:value={gamesOnly}
      aria-label={t('catalog.content')}
      title={t('catalog.gamesOnlyHint')}
    >
      <option value={true}>{t('catalog.gamesOnly')}</option>
      <option value={false}>{t('catalog.allContents')}</option>
    </select>
  </div>

  <div class="max-h-[52vh] overflow-y-auto rounded-lg border border-line">
    {#if torznabShown}
      {#snippet torznabTag()}<span class="tag">Torznab</span>{/snippet}
      {@render row(t('catalog.torznab'), t('catalog.torznabHint'), torznabTag, () => onpick({ kind: 'torznab' }))}
    {/if}
    {#each shown as definition (definition.id)}
      {#snippet tags()}
        <DefinitionChips {definition} added={added.includes(definition.id)} games={!gamesOnly} />
      {/snippet}
      {@render row(definition.name, definition.description, tags, () =>
        onpick({ kind: 'definition', id: definition.id }),
      )}
    {:else}
      {#if !torznabShown}
        <p class="py-10 text-center text-sm text-muted">{t('catalog.noMatch')}</p>
      {/if}
    {/each}
    {#if filtered.length > shown.length}
      <p class="py-2.5 text-center text-xs text-muted">
        {t('catalog.more', { count: filtered.length - shown.length })}
      </p>
    {/if}
  </div>

  {#if indexing && gamesOnly}
    <p class="mt-3 flex items-center gap-2 text-xs text-muted">
      <Spinner size={12} />
      {t('catalog.indexing', { done: listing.gamesIndexed, total: listing.definitions.length })}
    </p>
  {/if}
  <div class="mt-3 flex flex-wrap items-center gap-2 text-sm text-muted">
    <p class="min-w-0 flex-1 truncate" title={t('catalog.customHint')}>
      {t('catalog.customDir', { dir: listing.customDir })}
    </p>
    <button class="btn btn-ghost btn-sm" onclick={openFolder}>
      <Icon name="folder" size={14} />
      {t('catalog.openFolder')}
    </button>
    <button class="btn btn-ghost btn-sm" onclick={() => load(true)} disabled={reloading}>
      {#if reloading}<Spinner size={13} />{:else}<Icon name="refresh" size={14} />{/if}
      {t('catalog.reload')}
    </button>
  </div>
{/if}
