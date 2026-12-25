<script lang="ts">
  import { discoverApi, type GameSummary, libraryApi, type UnknownFolder } from '$lib/api';
  import Cover from '$lib/components/Cover.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  interface Props {
    folder: UnknownFolder | null;
    onclose: () => void;
    onassociated: (folder: UnknownFolder) => void;
  }

  let { folder, onclose, onassociated }: Props = $props();

  let query = $state('');
  let results = $state<GameSummary[]>([]);
  let hidden = $state(0);
  let searching = $state(false);
  let error = $state<string | null>(null);
  let saving = $state<string | null>(null);

  $effect(() => {
    if (folder) {
      query = folder.name;
      results = [];
      error = null;
      void search();
    }
  });

  async function search() {
    const term = query.trim();
    if (term.length < 2) return;
    searching = true;
    error = null;
    try {
      ({ items: results, hidden } = await discoverApi.search(term));
    } catch (err) {
      error = errorMessage(err);
    } finally {
      searching = false;
    }
  }

  async function choose(item: GameSummary) {
    if (!folder) return;
    saving = `${item.source}:${item.sourceId}`;
    try {
      const game = await libraryApi.associateFolder(folder.path, item.source, item.sourceId);
      notify('success', t('games.associated', { title: game.title }));
      onassociated(folder);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      saving = null;
    }
  }
</script>

<Modal open={folder !== null} title={t('games.associateTitle')} size="max-w-2xl" {onclose}>
  <div class="space-y-4 p-5 text-sm">
    <p class="text-muted">
      {t('games.associateHint', { folder: folder?.path ?? '' })}
    </p>
    <form
      class="flex gap-2"
      onsubmit={(event) => {
        event.preventDefault();
        void search();
      }}
    >
      <input class="input" bind:value={query} aria-label={t('discover.searchPlaceholder')} />
      <button class="btn" type="submit" disabled={searching}>
        {#if searching}<Spinner size={14} />{:else}<Icon name="search" size={15} />{/if}
        {t('games.search')}
      </button>
    </form>
    {#if error}
      <p class="text-danger">{error}</p>
    {/if}
    {#if !searching && results.length === 0 && !error}
      <p class="text-muted">
        {hidden > 0 ? `${t('discover.hidden', { count: hidden })} ${t('discover.hiddenHint')}` : t('games.noResult')}
      </p>
    {/if}
    <ul class="divide-y divide-line">
      {#each results as item (`${item.source}:${item.sourceId}`)}
        <li class="flex items-center gap-3 py-2">
          <Cover sources={[item.cover, item.coverFallback]} alt={item.title} class="h-16 w-11 shrink-0 rounded" />
          <div class="min-w-0 flex-1">
            <div class="truncate font-medium">{item.title}</div>
            <div class="text-xs text-subtle">
              {item.source === 'steam' ? 'Steam' : 'IGDB'}{item.releaseDate ? ` · ${item.releaseDate.slice(0, 4)}` : ''}
            </div>
          </div>
          <button class="btn btn-sm" onclick={() => choose(item)} disabled={saving !== null}>
            {#if saving === `${item.source}:${item.sourceId}`}<Spinner size={13} />{/if}
            {t('games.associate')}
          </button>
        </li>
      {/each}
    </ul>
  </div>
</Modal>
