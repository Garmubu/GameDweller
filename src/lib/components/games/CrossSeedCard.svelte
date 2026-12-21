<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import { crossSeedApi, type GameCrossSeed } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  interface Props {
    gameId: number;
  }

  let { gameId }: Props = $props();

  let shown = $state<GameCrossSeed | null>(null);
  let searching = $state(false);

  async function load(id: number) {
    try {
      const found = await crossSeedApi.ofGame(id);
      if (id === gameId) shown = found;
    } catch (error) {
      notifyError(error);
    }
  }

  $effect(() => {
    shown = null;
    void load(gameId);
  });

  onMount(() => {
    const unlisten = listen('downloads-changed', () => void load(gameId));
    return () => void unlisten.then((stop) => stop());
  });

  async function search() {
    searching = true;
    try {
      await crossSeedApi.search(gameId);
      notify('success', t('crossSeed.searchStarted'));
    } catch (error) {
      notifyError(error);
    } finally {
      searching = false;
    }
  }

  async function remove(infoHash: string) {
    try {
      await crossSeedApi.remove(infoHash);
      await load(gameId);
    } catch (error) {
      notifyError(error);
    }
  }

  const ratio = (value: number) =>
    value.toLocaleString(getLocale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 });
</script>

{#if shown && (shown.available || shown.seeds.length > 0)}
  <section>
    <div class="mb-2 flex items-center justify-between gap-3">
      <h2 class="label mb-0">{t('crossSeed.sharedOn')}</h2>
      {#if shown.available && !shown.problem}
        <button type="button" class="btn btn-sm" onclick={search} disabled={searching}>
          {#if searching}<Spinner size={14} />{:else}<Icon name="search" size={14} />{/if}
          {t('crossSeed.search')}
        </button>
      {/if}
    </div>
    {#if shown.problem}
      <p class="text-sm text-muted">{errorMessage({ code: shown.problem, message: shown.problem })}</p>
    {/if}
    {#if shown.seeds.length > 0}
      <ul class="card divide-y divide-line">
        {#each shown.seeds as seed (seed.infoHash)}
          <li class="flex items-center justify-between gap-3 px-4 py-2.5 text-sm">
            <span class="min-w-0 truncate" title={seed.name}>{seed.indexerName}</span>
            <span class="flex shrink-0 items-center gap-3 text-muted">
              <span>{t(`crossSeed.state.${seed.state}`)}</span>
              {#if seed.ratio !== null}<span>{t('crossSeed.ratio', { ratio: ratio(seed.ratio) })}</span>{/if}
              <button type="button" class="btn btn-sm" onclick={() => remove(seed.infoHash)}>
                {t('crossSeed.remove')}
              </button>
            </span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
