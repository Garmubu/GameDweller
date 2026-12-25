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
  import CardLayoutToggle from '$lib/components/games/CardLayoutToggle.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { appState } from '$lib/stores/settings.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { cardAspect, cardGrid } from '$lib/utils/cards';
  import { errorMessage } from '$lib/utils/errors';

  const SEARCH_DELAY_MS = 300;
  /** A search by publisher takes several requests: it waits for the end of the typing. */
  const COMPANY_DELAY_MS = 700;
  const SECTION_SIZE = 12;
  /** Games shown at first, then added by "Show more": a publisher may have hundreds. */
  const PAGE_SIZE = 60;

  let input = $state<HTMLInputElement | null>(null);
  let query = $state('');
  /** Searches the games of a publisher or a studio, instead of a game. */
  let byCompany = $state(false);
  let shown = $state(PAGE_SIZE);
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
  const layout = $derived(appState.settings.gameCardLayout);

  function keyOf(item: { source: GameSource; sourceId: number }): string {
    return `${item.source}:${item.sourceId}`;
  }

  async function runSearch(term: string) {
    const id = ++searchId;
    searching = true;
    searchError = null;
    try {
      const response = await (byCompany ? discoverApi.company(term) : discoverApi.search(term));
      if (id !== searchId) return;
      results = response;
      shown = PAGE_SIZE;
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
    timer = setTimeout(() => void runSearch(term), byCompany ? COMPANY_DELAY_MS : SEARCH_DELAY_MS);
  }

  /** Switches between the games and the publishers; what was typed is searched again. */
  function toggleCompany() {
    byCompany = !byCompany;
    searchId++;
    results = null;
    clearTimeout(timer);
    if (searchActive) void runSearch(query.trim());
    input?.focus();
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
      notifyError(error);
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

{#snippet gameGrid(items: GameSummary[])}
  <div class={['grid gap-x-4 gap-y-5', cardGrid(layout)]}>
    {#each items as item (keyOf(item))}
      <GameCard
        title={item.title}
        cover={item.cover}
        coverFallback={item.coverFallback}
        landscape={item.landscape}
        {layout}
        libraryId={item.libraryId}
        subtitle={item.source === 'igdb' ? 'IGDB' : null}
        adding={adding === keyOf(item)}
        onopen={() => (target = { source: item.source, id: item.sourceId })}
        onadd={() => add(item)}
      />
    {/each}
  </div>
{/snippet}

<div class="mx-auto max-w-7xl px-8 py-7">
  <PageHeader title={t('discover.title')} subtitle={t('discover.subtitle')}>
    {#snippet actions()}
      <CardLayoutToggle />
    {/snippet}
  </PageHeader>

  <div class="mb-8 flex gap-3">
    <div class="relative flex-1">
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
        class="input h-13 rounded-2xl pr-28 pl-12 text-base [&::-webkit-search-cancel-button]:hidden"
        placeholder={t(byCompany ? 'discover.companyPlaceholder' : 'discover.searchPlaceholder')}
        aria-label={t(byCompany ? 'discover.companyPlaceholder' : 'discover.searchPlaceholder')}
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
    <button
      class={['btn rounded-2xl px-4', byCompany && 'border-accent/60 bg-accent/15 text-accent']}
      aria-pressed={byCompany}
      title={t('discover.byCompanyHint')}
      onclick={toggleCompany}
    >
      <Icon name="building" size={18} />
      {t('discover.byCompany')}
    </button>
  </div>

  {#if searchActive}
    {#if results && results.items.length === 0 && results.steam.state === 'error'}
      <EmptyState icon="alert" title={t('errors.generic')} description={t('discover.steamUnavailable')}>
        <button class="btn" onclick={() => runSearch(query.trim())} disabled={searching}>
          <Icon name="refresh" size={16} />
          {t('common.retry')}
        </button>
      </EmptyState>
    {:else if results}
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
      {#if results.items.length === 0 && results.hidden > 0}
        <EmptyState
          icon="info"
          title={t('discover.hidden', { count: results.hidden })}
          description={t('discover.hiddenHint')}
        />
      {:else if results.items.length === 0}
        <EmptyState
          icon="search"
          title={t(byCompany ? 'discover.noCompany' : 'discover.noResults', { query: query.trim() })}
          description={byCompany
            ? t('discover.noCompanyHint')
            : results.igdb.state === 'disabled'
              ? t('discover.igdbHint')
              : undefined}
        />
      {:else}
        {#if results.companies.length > 0}
          <h2 class="mb-4 text-lg font-semibold">
            {results.companies.join(' · ')}
            <span class="ml-1 text-sm font-normal text-muted">
              {t('discover.companyGames', { count: results.items.length })}
            </span>
          </h2>
        {/if}
        {@render gameGrid(results.items.slice(0, shown))}
        {#if results.items.length > shown}
          <div class="mt-6 flex justify-center">
            <button class="btn" onclick={() => (shown += PAGE_SIZE)}>{t('game.showMore')}</button>
          </div>
        {/if}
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
          <div class={['grid gap-4', cardGrid(layout)]}>
            {#each Array.from({ length: 6 }, (_, i) => i) as cell (cell)}
              <div class={['animate-pulse rounded-xl bg-elevated', cardAspect(layout)]}></div>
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
          {@render gameGrid(section.items.slice(0, SECTION_SIZE))}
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
