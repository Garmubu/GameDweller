<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { type Game, libraryApi, toApiError } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Cover from '$lib/components/Cover.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import ManualSearch from '$lib/components/ManualSearch.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { formatDateTime, formatReleaseDate } from '$lib/utils/format';

  const gameId = $derived(Number(page.params.id));

  let game = $state<Game | null>(null);
  let error = $state<string | null>(null);
  let refreshing = $state(false);
  let confirmRemove = $state(false);
  let removing = $state(false);
  let zoomed = $state<string | null>(null);

  async function load(id: number) {
    error = null;
    try {
      game = await libraryApi.get(id);
    } catch (err) {
      error = toApiError(err).message;
    }
  }

  $effect(() => {
    game = null;
    void load(gameId);
  });

  async function refresh() {
    if (!game) return;
    refreshing = true;
    try {
      game = await libraryApi.refreshMetadata(game.id);
      notify('success', t('game.refreshed'));
    } catch (err) {
      notify('error', toApiError(err).message);
    } finally {
      refreshing = false;
    }
  }

  async function remove() {
    if (!game) return;
    removing = true;
    try {
      await libraryApi.remove(game.id);
      notify('success', t('game.removed', { title: game.title }));
      await goto(resolve('/library'));
    } catch (err) {
      notify('error', toApiError(err).message);
    } finally {
      removing = false;
      confirmRemove = false;
    }
  }

  const releaseLabel = $derived.by(() => {
    if (!game) return '';
    if (game.releaseDate && /^\d{4}-\d{2}-\d{2}$/.test(game.releaseDate)) {
      return formatReleaseDate(game.releaseDate, getLocale());
    }
    return game.releaseDateLabel ?? t('common.unknown');
  });
</script>

{#if error}
  <div class="mx-auto max-w-6xl px-8 py-7">
    <EmptyState icon="alert" title={t('errors.generic')} description={error}>
      <a class="btn" href={resolve('/library')}>
        <Icon name="chevronLeft" size={16} />
        {t('nav.library')}
      </a>
    </EmptyState>
  </div>
{:else if !game}
  <div class="flex h-full items-center justify-center"><Spinner size={26} /></div>
{:else}
  <div class="relative h-72 overflow-hidden">
    <Cover
      sources={[game.images.hero, game.images.header, game.images.coverFallback]}
      alt={game.title}
      letterbox={false}
      class="h-full w-full"
    />
    <div class="absolute inset-0 bg-gradient-to-t from-bg via-bg/50 to-bg/10"></div>
    <a
      href={resolve('/library')}
      class="btn btn-sm absolute top-5 left-6 border-white/10 bg-black/40 text-white backdrop-blur hover:bg-black/60"
    >
      <Icon name="chevronLeft" size={15} />
      {t('nav.library')}
    </a>
  </div>

  <div class="mx-auto -mt-36 max-w-6xl px-8 pb-10">
    <div class="relative grid grid-cols-[13rem_1fr] gap-8">
      <Cover
        sources={[game.images.cover, game.images.coverFallback]}
        alt={game.title}
        class="aspect-[2/3] w-52 rounded-2xl border border-line shadow-panel"
      />
      <div class="min-w-0 pt-20">
        <div class="flex flex-wrap items-center gap-3">
          <h1 class="text-3xl font-semibold tracking-tight">{game.title}</h1>
          <StatusBadge status={game.status} />
        </div>
        {#if game.status === 'error' && game.statusDetail}
          <p class="mt-2 text-sm text-danger">{game.statusDetail}</p>
        {/if}
        <div class="mt-3 flex flex-wrap items-center gap-x-5 gap-y-1 text-sm text-muted">
          <span class="inline-flex items-center gap-1.5"><Icon name="clock" size={14} />{releaseLabel}</span>
          <span>{t('game.addedOn', { date: formatDateTime(game.addedAt, getLocale()) })}</span>
          {#if game.steamAppid}
            <span class="chip">Steam {game.steamAppid}</span>
          {:else if game.igdbId}
            <span class="chip">IGDB {game.igdbId}</span>
          {/if}
        </div>
        {#if game.genres.length > 0}
          <div class="mt-3 flex flex-wrap gap-1.5">
            {#each game.genres as genre (genre)}
              <span class="chip">{genre}</span>
            {/each}
          </div>
        {/if}

        <div class="mt-6 flex flex-wrap gap-2">
          <button class="btn" onclick={refresh} disabled={refreshing}>
            {#if refreshing}<Spinner size={15} />{:else}<Icon name="refresh" size={16} />{/if}
            {t('game.refreshMetadata')}
          </button>
          <button class="btn btn-ghost text-danger" onclick={() => (confirmRemove = true)}>
            <Icon name="trash" size={16} />
            {t('game.remove')}
          </button>
        </div>
      </div>
    </div>

    <div class="mt-10 space-y-8">
      {#key game.id}
        <ManualSearch gameId={game.id} onsearched={() => game && load(game.id)} />
      {/key}

      {#if game.description}
        <section>
          <h2 class="label">{t('game.about')}</h2>
          <p class="max-w-3xl text-sm leading-relaxed whitespace-pre-line text-fg/90">{game.description}</p>
        </section>
      {/if}

      {#if game.images.screenshots.length > 0}
        <section>
          <h2 class="label">{t('discover.screenshots')}</h2>
          <div class="flex gap-3 overflow-x-auto pb-2">
            {#each game.images.screenshots as shot (shot.full)}
              <button
                class="shrink-0 overflow-hidden rounded-lg border border-line hover:border-accent"
                onclick={() => (zoomed = shot.full)}
              >
                <img src={shot.thumbnail} alt="" loading="lazy" class="h-36 w-auto" />
              </button>
            {/each}
          </div>
        </section>
      {/if}
    </div>
  </div>

  <ConfirmDialog
    open={confirmRemove}
    title={t('game.removeTitle')}
    message={t('game.removeMessage', { title: game.title })}
    confirmLabel={t('game.remove')}
    danger
    busy={removing}
    onconfirm={remove}
    oncancel={() => (confirmRemove = false)}
  />
{/if}

{#if zoomed}
  <button
    class="fixed inset-0 z-50 flex cursor-zoom-out items-center justify-center bg-black/85 p-8"
    onclick={() => (zoomed = null)}
    aria-label={t('common.close')}
  >
    <img src={zoomed} alt="" class="max-h-full max-w-full rounded-lg shadow-panel" />
  </button>
{/if}
