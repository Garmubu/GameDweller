<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { type DlcInfo, discoverApi, type GameDetails, type GameSource, libraryApi } from '$lib/api';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { formatReleaseDate } from '$lib/utils/format';
  import { errorMessage } from '$lib/utils/errors';

  import Cover from './Cover.svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import Spinner from './Spinner.svelte';

  interface Props {
    /** Game to show, or `null` when the panel is closed. */
    target: { source: GameSource; id: number } | null;
    onclose: () => void;
    onadded?: (gameId: number) => void;
  }

  let { target, onclose, onadded }: Props = $props();

  let details = $state<GameDetails | null>(null);
  let error = $state<string | null>(null);
  let dlcs = $state<DlcInfo[] | null>(null);
  let dlcError = $state<string | null>(null);
  let adding = $state(false);
  let zoomed = $state<string | null>(null);
  let requestId = 0;

  $effect(() => {
    const current = target;
    details = null;
    error = null;
    dlcs = null;
    dlcError = null;
    zoomed = null;
    if (!current) return;
    const id = ++requestId;
    discoverApi
      .details(current.source, current.id)
      .then((result) => {
        if (id !== requestId) return;
        details = result;
        if (result.source === 'steam' && result.dlcAppids.length > 0) {
          discoverApi
            .dlcs(result.sourceId)
            .then((list) => {
              if (id === requestId) dlcs = list;
            })
            .catch((err: unknown) => {
              if (id === requestId) dlcError = errorMessage(err);
            });
        }
      })
      .catch((err: unknown) => {
        if (id === requestId) error = errorMessage(err);
      });
  });

  async function add() {
    if (!details) return;
    adding = true;
    try {
      const game = await libraryApi.add(details.source, details.sourceId);
      details = { ...details, libraryId: game.id };
      notify('success', t('discover.added', { title: game.title }));
      onadded?.(game.id);
    } catch (err) {
      notify('error', errorMessage(err));
    } finally {
      adding = false;
    }
  }

  function openInLibrary(id: number) {
    onclose();
    void goto(resolve('/library/[id]', { id: String(id) }));
  }
</script>

<Modal open={target !== null} onclose={onclose} size="max-w-4xl" title={details?.title ?? ''}>
  {#if error}
    <div class="p-8 text-center text-sm text-danger">{error}</div>
  {:else if !details}
    <div class="flex h-72 items-center justify-center"><Spinner size={26} /></div>
  {:else}
    <div class="relative h-56 overflow-hidden">
      <Cover
        sources={[details.images.hero, details.images.header, details.images.coverFallback]}
        alt={details.title}
        letterbox={false}
        class="h-full w-full"
      />
      <div class="absolute inset-0 bg-gradient-to-t from-panel via-panel/40 to-transparent"></div>
    </div>

    <div class="-mt-24 grid grid-cols-[10rem_1fr] gap-6 px-6 pb-6">
      <Cover
        sources={[details.images.cover, details.images.coverFallback]}
        alt={details.title}
        class="relative aspect-[2/3] w-40 rounded-xl border border-line shadow-panel"
      />
      <div class="relative min-w-0 pt-16">
        <h2 class="text-2xl font-semibold tracking-tight">{details.title}</h2>
        <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-muted">
          <span class="inline-flex items-center gap-1.5">
            <Icon name="clock" size={14} />
            {details.releaseDate && /^\d{4}-\d{2}-\d{2}$/.test(details.releaseDate)
              ? formatReleaseDate(details.releaseDate, getLocale())
              : (details.releaseDateLabel ?? t('common.unknown'))}
          </span>
          {#if details.developers.length > 0}
            <span>{details.developers.join(', ')}</span>
          {/if}
          <span class="chip">{details.source === 'steam' ? 'Steam' : 'IGDB'}</span>
        </div>
        {#if details.genres.length > 0}
          <div class="mt-3 flex flex-wrap gap-1.5">
            {#each details.genres as genre (genre)}
              <span class="chip">{genre}</span>
            {/each}
          </div>
        {/if}
        <div class="mt-4 flex flex-wrap gap-2">
          {#if details.libraryId}
            {@const libraryId = details.libraryId}
            <button class="btn" onclick={() => openInLibrary(libraryId)}>
              <Icon name="library" size={16} />
              {t('discover.openInLibrary')}
            </button>
          {:else if !details.isGame}
            <div class="rounded-lg border border-line bg-elevated px-3 py-2 text-sm">
              <div class="flex items-center gap-2 font-medium">
                <Icon name="alert" size={15} class="text-warning" />
                {t('discover.notAGame')}
              </div>
              <p class="mt-1 text-xs text-muted">{t('discover.notAGameHint')}</p>
            </div>
          {:else}
            <button class="btn btn-primary" onclick={add} disabled={adding}>
              {#if adding}<Spinner size={15} class="text-accent-fg" />{:else}<Icon
                  name="plus"
                  size={16}
                />{/if}
              {t('discover.addToLibrary')}
            </button>
          {/if}
        </div>
        {#if details.isGame && details.comingSoon && !details.libraryId}
          <p class="mt-2 text-xs text-muted">{t('discover.comingSoonHint')}</p>
        {/if}
      </div>

      <div class="col-span-2 space-y-6">
        {#if details.description}
          <p class="text-sm leading-relaxed whitespace-pre-line text-fg/90">{details.description}</p>
        {/if}

        {#if details.images.screenshots.length > 0}
          <section>
            <h3 class="label">{t('discover.screenshots')}</h3>
            <div class="flex gap-2 overflow-x-auto pb-2">
              {#each details.images.screenshots as shot (shot.full)}
                <button
                  class="shrink-0 overflow-hidden rounded-lg border border-line hover:border-accent"
                  onclick={() => (zoomed = shot.full)}
                >
                  <img src={shot.thumbnail} alt="" loading="lazy" class="h-28 w-auto" />
                </button>
              {/each}
            </div>
          </section>
        {/if}

        {#if details.dlcAppids.length > 0}
          <section>
            <h3 class="label">{t('discover.dlcs', { count: details.dlcAppids.length })}</h3>
            {#if dlcError}
              <p class="text-sm text-danger">{dlcError}</p>
            {:else if dlcs === null}
              <div class="flex items-center gap-2 text-sm text-muted">
                <Spinner size={14} />
                {t('common.loading')}
              </div>
            {:else}
              <ul class="divide-y divide-line rounded-xl border border-line">
                {#each dlcs as dlc (dlc.appid)}
                  <li class="flex items-center gap-3 px-3 py-2">
                    {#if dlc.header}
                      <img src={dlc.header} alt="" loading="lazy" class="h-9 w-20 rounded object-cover" />
                    {/if}
                    <span class="min-w-0 flex-1 truncate text-sm">{dlc.title}</span>
                    {#if dlc.releaseDateLabel}
                      <span class="text-xs text-subtle">{dlc.releaseDateLabel}</span>
                    {/if}
                  </li>
                {/each}
              </ul>
            {/if}
          </section>
        {/if}
      </div>
    </div>
  {/if}
</Modal>

{#if zoomed}
  <button
    class="fixed inset-0 z-50 flex cursor-zoom-out items-center justify-center bg-black/85 p-8"
    onclick={() => (zoomed = null)}
    aria-label={t('common.close')}
  >
    <img src={zoomed} alt="" class="max-h-full max-w-full rounded-lg shadow-panel" />
  </button>
{/if}
