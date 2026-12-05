<script lang="ts">
  import { onMount } from 'svelte';

  import {
    discoverApi,
    type FeaturedResponse,
    type GameSource,
    type GameSummary,
    libraryApi,
    type SearchResponse,
  } from '$lib/api';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import GameCard from '$lib/components/GameCard.svelte';
  import GameDetailsPanel from '$lib/components/GameDetailsPanel.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { errorMessage } from '$lib/utils/errors';

  const SEARCH_DELAY_MS = 300;
  const SECTION_SIZE = 12;

  let input = $state<HTMLInputElement | null>(null);
  let query = $state('');
  let results = $state<SearchResponse | null>(null);
  let searching = $state(false);
  let searchError = $state<string | null>(null);
  let featured = $state<FeaturedResponse | null>(null);
  let featuredError = $state<string | null>(null);
  let target = $state<{ source: GameSource; id: number } | null>(null);
  let adding = $state<string | null>(null);

  let timer: ReturnType<typeof setTimeout> | undefined;
  let searchId = 0;

  const searchActive = $derived(query.trim().length >= 2);

  function keyOf(item: { source: GameSource; sourceId: number }): string {
    return `${item.source}:${item.sourceId}`;
  }

  async function runSearch(term: string) {
    const id = ++searchId;
    searching = true;
    searchError = null;
    try {
      const response = await discoverApi.search(term);
      if (id === searchId) results = response;
    } catch (error) {
      if (id === searchId) searchError = errorMessage(error);
    } finally {
      if (id === searchId) searching = false;
    }
  }

  function onInput() {
    clearTimeout(timer);
    const term = query.trim();
    if (term.length < 2) {
      searchId++;
      results = null;
      searching = false;
      return;
    }
    timer = setTimeout(() => void runSearch(term), SEARCH_DELAY_MS);
  }

  function clearSearch() {
    query = '';
    onInput();
    input?.focus();
  }

  async function loadFeatured() {
    featuredError = null;
    try {
      featured = await discoverApi.featured();
    } catch (error) {
      featuredError = errorMessage(error);
    }
  }

  function markAdded(source: GameSource, sourceId: number, gameId: number) {
    const update = (items: GameSummary[]) => {
      for (const item of items) {
        if (item.source === source && item.sourceId === sourceId) item.libraryId = gameId;
      }
    };
    if (results) update(results.items);
    for (const section of featured?.sections ?? []) update(section.items);
  }

  async function add(item: GameSummary) {
    adding = keyOf(item);
    try {
      const game = await libraryApi.add(item.source, item.sourceId);
      markAdded(item.source, item.sourceId, game.id);
      notify('success', t('discover.added', { title: game.title }));
    } catch (error) {
      notify('error', errorMessage(error));
    } finally {
      adding = null;
    }
  }

  onMount(() => {
    input?.focus();
    void loadFeatured();
    return () => clearTimeout(timer);
  });

  $effect(() => {
    if (ui.searchFocusRequest > 0) {
      input?.focus();
      input?.select();
    }
  });
</script>

<div class="mx-auto max-w-7xl px-8 py-7">
  <PageHeader title={t('discover.title')} subtitle={t('discover.subtitle')} />

  <div class="relative mb-8">
    <Icon name="search" size={20} class="pointer-events-none absolute top-1/2 left-4 -translate-y-1/2 text-subtle" />
    <input
      bind:this={input}
      bind:value={query}
      oninput={onInput}
      onkeydown={(event) => {
        if (event.key === 'Enter' && searchActive) {
          clearTimeout(timer);
          void runSearch(query.trim());
        } else if (event.key === 'Escape') {
          clearSearch();
        }
      }}
      type="search"
      class="input h-13 rounded-2xl pr-28 pl-12 text-base"
      placeholder={t('discover.searchPlaceholder')}
      aria-label={t('discover.searchPlaceholder')}
      spellcheck="false"
      autocomplete="off"
    />
    <div class="absolute top-1/2 right-3 flex -translate-y-1/2 items-center gap-2">
      {#if searching}<Spinner size={16} />{/if}
      {#if query}
        <button class="btn btn-ghost btn-sm" onclick={clearSearch} aria-label={t('common.clear')}>
          <Icon name="close" size={15} />
        </button>
      {:else}
        <kbd class="rounded-md border border-line bg-elevated px-1.5 py-0.5 font-mono text-[11px] text-subtle">Ctrl K</kbd>
      {/if}
    </div>
  </div>

  {#if searchActive}
    {#if results}
      {#if results.steam.state === 'error'}
        <div class="mb-4 flex items-center gap-2 rounded-lg bg-warning/10 px-3 py-2 text-sm text-warning">
          <Icon name="alert" size={16} />
          {t('discover.steamUnavailable')}
        </div>
      {/if}
      {#if results.igdb.state === 'error'}
        <div class="mb-4 flex items-center gap-2 rounded-lg bg-warning/10 px-3 py-2 text-sm text-warning">
          <Icon name="alert" size={16} />
          {t('discover.igdbUnavailable')}
        </div>
      {/if}
      {#if results.stale}
        <p class="mb-4 text-xs text-subtle">{t('discover.stale')}</p>
      {/if}
      {#if results.items.length === 0}
        <EmptyState icon="search" title={t('discover.noResults', { query: query.trim() })} description={results.igdb.state === 'disabled' ? t('discover.igdbHint') : undefined} />
      {:else}
        <div class="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-x-4 gap-y-5">
          {#each results.items as item (keyOf(item))}
            <GameCard
              title={item.title}
              cover={item.cover}
              coverFallback={item.coverFallback}
              libraryId={item.libraryId}
              subtitle={item.source === 'igdb' ? 'IGDB' : null}
              adding={adding === keyOf(item)}
              onopen={() => (target = { source: item.source, id: item.sourceId })}
              onadd={() => add(item)}
            />
          {/each}
        </div>
        {#if results.igdb.state === 'disabled'}
          <p class="mt-6 text-center text-xs text-subtle">{t('discover.igdbHint')}</p>
        {/if}
      {/if}
    {:else if searchError}
      <EmptyState icon="alert" title={t('errors.generic')} description={searchError} />
    {:else}
      <div class="flex justify-center py-16"><Spinner size={26} /></div>
    {/if}
  {:else if featuredError && !featured}
    <EmptyState icon="alert" title={t('discover.featuredUnavailable')} description={featuredError}>
      <button class="btn" onclick={loadFeatured}>
        <Icon name="refresh" size={16} />
        {t('common.retry')}
      </button>
    </EmptyState>
  {:else if !featured}
    <div class="space-y-10">
      {#each [0, 1] as row (row)}
        <div>
          <div class="mb-4 h-5 w-48 animate-pulse rounded bg-elevated"></div>
          <div class="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-4">
            {#each Array.from({ length: 6 }, (_, i) => i) as cell (cell)}
              <div class="aspect-[2/3] animate-pulse rounded-xl bg-elevated"></div>
            {/each}
          </div>
        </div>
      {/each}
    </div>
  {:else}
    {#if featured.stale}
      <p class="mb-4 text-xs text-subtle">{t('discover.stale')}</p>
    {/if}
    <div class="space-y-10">
      {#each featured.sections as section (section.id)}
        <section>
          <h2 class="mb-4 text-lg font-semibold">{t(`discover.sections.${section.id}`)}</h2>
          <div class="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-x-4 gap-y-5">
            {#each section.items.slice(0, SECTION_SIZE) as item (keyOf(item))}
              <GameCard
                title={item.title}
                cover={item.cover}
                coverFallback={item.coverFallback}
                libraryId={item.libraryId}
                discountPercent={item.discountPercent}
                adding={adding === keyOf(item)}
                onopen={() => (target = { source: item.source, id: item.sourceId })}
                onadd={() => add(item)}
              />
            {/each}
          </div>
        </section>
      {/each}
    </div>
  {/if}
</div>

<GameDetailsPanel
  {target}
  onclose={() => (target = null)}
  onadded={(gameId) => {
    if (target) markAdded(target.source, target.id, gameId);
  }}
/>
