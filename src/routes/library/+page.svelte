<script lang="ts">
  import { onMount } from 'svelte';

  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import {
    type Game,
    GAME_STATUSES,
    type GameStatus,
    libraryApi,
    type LibraryQuery,
    type LibrarySort,
    updatesApi,
    type UpdateStatus,
  } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import Cover from '$lib/components/Cover.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import GameCard from '$lib/components/GameCard.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import CardLayoutToggle from '$lib/components/games/CardLayoutToggle.svelte';
  import InstallBadges from '$lib/components/games/InstallBadges.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { appState } from '$lib/stores/settings.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { cardGrid } from '$lib/utils/cards';
  import { formatDateTime, releaseLabel } from '$lib/utils/format';
  import { readPreference, writePreference } from '$lib/utils/preferences';
  import { errorMessage } from '$lib/utils/errors';

  type View = 'grid' | 'list';
  const SORTS: LibrarySort[] = ['title', 'added_at', 'release_date', 'status'];

  let view = $state<View>(readPreference<View>('library.view', 'grid'));
  const layout = $derived(appState.settings.gameCardLayout);
  let query = $state<LibraryQuery>(
    readPreference<LibraryQuery>('library.query', {
      sort: 'title',
      descending: false,
      status: null,
      genre: null,
      search: null,
    }),
  );
  let games = $state<Game[] | null>(null);
  let total = $state(0);
  let genres = $state<string[]>([]);
  let error = $state<string | null>(null);
  let loadId = 0;

  /** Installed games that have an update. */
  let updateCount = $state(0);
  let updateStatus = $state<UpdateStatus>({ current: null, waiting: 0 });

  const filtered = $derived(
    query.status !== null || query.genre !== null || !!query.search || query.updatesOnly === true,
  );
  const checking = $derived(updateStatus.current !== null || updateStatus.waiting > 0);

  async function checkUpdates() {
    try {
      const added = await updatesApi.checkAll();
      notify('info', added > 0 ? t('update.checkStarted', { count: added }) : t('update.nothingToCheck'));
    } catch (err) {
      notifyError(err);
    }
  }

  async function load() {
    const id = ++loadId;
    error = null;
    try {
      const [list, allGenres, all] = await Promise.all([
        libraryApi.list($state.snapshot(query)),
        libraryApi.genres(),
        filtered
          ? libraryApi.list({ sort: 'title', descending: false, status: null, genre: null, search: null })
          : Promise.resolve(null),
      ]);
      if (id !== loadId) return;
      games = list;
      genres = allGenres;
      total = all ? all.length : list.length;
      updateCount = (all ?? list).filter((game) => game.install?.updateAvailable).length;
    } catch (err) {
      if (id === loadId) error = errorMessage(err);
    }
  }

  function update(patch: Partial<LibraryQuery>) {
    query = { ...query, ...patch };
    writePreference('library.query', { ...query, search: null });
    void load();
  }

  function setView(next: View) {
    view = next;
    writePreference('library.view', next);
  }

  function open(game: Game) {
    void goto(resolve('/library/[id]', { id: String(game.id) }));
  }

  onMount(() => {
    void load();
    void updatesApi.status().then((status) => (updateStatus = status)).catch(() => {});
    const stopLibrary = onEvent('library-changed', () => void load());
    const stopUpdates = onEvent('updates-changed', (status) => (updateStatus = status));
    return () => {
      stopLibrary();
      stopUpdates();
    };
  });
</script>

<div class="mx-auto max-w-7xl px-8 py-7">
  <PageHeader
    title={t('library.title')}
    subtitle={games ? t('library.count', { count: total }) : undefined}
  >
    {#snippet actions()}
      <button class="btn btn-sm" onclick={checkUpdates} disabled={checking} title={t('update.checkAllHelp')}>
        {#if checking}<Spinner size={13} />{:else}<Icon name="refresh" size={14} />{/if}
        {checking ? t('update.checking', { count: updateStatus.waiting + 1 }) : t('update.checkAll')}
      </button>
      {#if view === 'grid'}<CardLayoutToggle />{/if}
      <div class="flex rounded-lg border border-line p-0.5" role="group" aria-label={t('library.view')}>
        <button
          class={['rounded-md px-2 py-1.5', view === 'grid' ? 'bg-hover text-fg' : 'text-subtle hover:text-fg']}
          onclick={() => setView('grid')}
          aria-pressed={view === 'grid'}
          aria-label={t('library.grid')}
        >
          <Icon name="grid" size={16} />
        </button>
        <button
          class={['rounded-md px-2 py-1.5', view === 'list' ? 'bg-hover text-fg' : 'text-subtle hover:text-fg']}
          onclick={() => setView('list')}
          aria-pressed={view === 'list'}
          aria-label={t('library.list')}
        >
          <Icon name="list" size={16} />
        </button>
      </div>
    {/snippet}
  </PageHeader>

  <div class="mb-6 flex flex-wrap items-center gap-3">
    <div class="relative min-w-56 flex-1">
      <Icon name="search" size={16} class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-subtle" />
      <input
        class="input pl-9"
        type="search"
        placeholder={t('library.filterPlaceholder')}
        value={query.search ?? ''}
        oninput={(event) => update({ search: event.currentTarget.value || null })}
      />
    </div>
    <select
      class="input w-auto"
      aria-label={t('library.status')}
      value={query.status ?? ''}
      onchange={(event) => update({ status: (event.currentTarget.value || null) as GameStatus | null })}
    >
      <option value="">{t('library.allStatuses')}</option>
      {#each GAME_STATUSES as status (status)}
        <option value={status}>{t(`status.${status}`)}</option>
      {/each}
    </select>
    {#if updateCount > 0 || query.updatesOnly}
      <button
        class={['btn', query.updatesOnly && 'border-accent text-accent-strong']}
        aria-pressed={query.updatesOnly === true}
        onclick={() => update({ updatesOnly: !query.updatesOnly })}
      >
        {t('update.filter', { count: updateCount })}
      </button>
    {/if}
    <select
      class="input w-auto"
      aria-label={t('library.genre')}
      value={query.genre ?? ''}
      onchange={(event) => update({ genre: event.currentTarget.value || null })}
    >
      <option value="">{t('library.allGenres')}</option>
      {#each genres as genre (genre)}
        <option value={genre}>{genre}</option>
      {/each}
    </select>
    <div class="flex items-center gap-1">
      <select
        class="input w-auto"
        aria-label={t('library.sortBy')}
        value={query.sort}
        onchange={(event) => update({ sort: event.currentTarget.value as LibrarySort })}
      >
        {#each SORTS as sort (sort)}
          <option value={sort}>{t(`library.sort.${sort}`)}</option>
        {/each}
      </select>
      <button
        class="btn btn-ghost"
        onclick={() => update({ descending: !query.descending })}
        aria-label={query.descending ? t('library.descending') : t('library.ascending')}
        title={query.descending ? t('library.descending') : t('library.ascending')}
      >
        <Icon name="sort" size={16} class={query.descending ? 'rotate-180' : ''} />
      </button>
    </div>
  </div>

  {#if error}
    <EmptyState icon="alert" title={t('errors.generic')} description={error}>
      <button class="btn" onclick={load}>{t('common.retry')}</button>
    </EmptyState>
  {:else if games === null}
    <div class="flex justify-center py-20"><Spinner size={26} /></div>
  {:else if games.length === 0}
    {#if filtered}
      <EmptyState icon="search" title={t('library.noMatch')} description={t('library.noMatchHint')} />
    {:else}
      <EmptyState icon="library" title={t('library.empty')} description={t('library.emptyHint')}>
        <a class="btn btn-primary" href={resolve('/discover')}>
          <Icon name="discover" size={16} />
          {t('nav.discover')}
        </a>
      </EmptyState>
    {/if}
  {:else if view === 'grid'}
    <div class={['grid gap-x-4 gap-y-5', cardGrid(layout)]}>
      {#each games as game (game.id)}
        <GameCard
          title={game.title}
          cover={game.images.cover}
          coverFallback={game.images.coverFallback}
          landscape={game.images.landscape}
          {layout}
          onopen={() => open(game)}
        >
          {#snippet badge()}
            <span class="flex flex-col items-end gap-1">
              <StatusBadge status={game.status} releaseState={game.releaseState} removing={game.removal !== null} class="shadow-sm backdrop-blur" />
              <InstallBadges install={game.install} compact class="shadow-sm backdrop-blur" />
            </span>
          {/snippet}
        </GameCard>
      {/each}
    </div>
  {:else}
    <div class="card overflow-hidden">
      <table class="w-full text-sm">
        <thead class="border-b border-line text-left text-xs tracking-wide text-subtle uppercase">
          <tr>
            <th class="px-4 py-3 font-semibold">{t('library.columns.title')}</th>
            <th class="px-4 py-3 font-semibold">{t('library.columns.status')}</th>
            <th class="px-4 py-3 font-semibold">{t('library.columns.release')}</th>
            <th class="px-4 py-3 font-semibold">{t('library.columns.added')}</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-line">
          {#each games as game (game.id)}
            <tr class="hover:bg-hover">
              <td class="px-4 py-2">
                <a
                  class="flex items-center gap-3 hover:text-accent-strong"
                  href={resolve('/library/[id]', { id: String(game.id) })}
                >
                  <Cover
                    sources={[game.images.cover, game.images.coverFallback]}
                    alt={game.title}
                    class="h-12 w-8 shrink-0 rounded"
                  />
                  <span class="font-medium">{game.title}</span>
                </a>
              </td>
              <td class="px-4 py-2">
                <span class="flex flex-wrap gap-1">
                  <StatusBadge status={game.status} releaseState={game.releaseState} removing={game.removal !== null} />
                  <InstallBadges install={game.install} />
                </span>
              </td>
              <td class="px-4 py-2 text-muted">{releaseLabel(game.releaseDate, game.releaseDateLabel, getLocale())}</td>
              <td class="px-4 py-2 text-muted">{formatDateTime(game.addedAt, getLocale())}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>
