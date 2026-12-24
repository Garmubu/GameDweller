<script lang="ts">
  import { onMount } from 'svelte';

  import { dlcApi, type DlcInfo, type GameDlc, type GameDlcs } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import Icon from '$lib/components/Icon.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';

  import DlcRow from './DlcRow.svelte';

  /** DLC of a game of the library: what is installed, and what can be searched. */
  interface Props {
    gameId: number;
    /** The game is installed: its DLC have a state. */
    installed: boolean;
    onsearch: (dlc: DlcInfo) => void;
  }

  let { gameId, installed, onsearch }: Props = $props();

  /** DLC shown before the user asks for the others. */
  const SHOWN = 6;

  let found = $state<GameDlcs | null>(null);
  let showAll = $state(false);

  const shown = $derived(showAll ? (found?.dlcs ?? []) : (found?.dlcs.slice(0, SHOWN) ?? []));
  const hidden = $derived((found?.dlcs.length ?? 0) - shown.length);

  async function load(id: number) {
    try {
      const dlcs = await dlcApi.forGame(id);
      if (id === gameId) found = dlcs;
    } catch {
      // Steam does not answer: the section stays as it is
    }
  }

  $effect(() => {
    found = null;
    showAll = false;
    void load(gameId);
  });

  onMount(() =>
    onEvent('library-changed', (id) => {
      if (id === null || id === gameId) void load(gameId);
    }),
  );

  async function setInstalled(dlc: GameDlc, value: boolean) {
    try {
      await dlcApi.setInstalled(gameId, dlc, value);
    } catch (error) {
      notifyError(error);
    }
  }
</script>

{#if found && found.dlcs.length > 0}
  <section>
    <h2 class="label">{t('dlc.section')}</h2>
    {#if found.announced}
      <p class="mb-2 flex items-center gap-2 rounded-lg bg-elevated px-3 py-2 text-sm text-muted">
        <Icon name="info" size={15} class="shrink-0" />
        {t('dlc.announced')}
      </p>
    {/if}
    <ul class="card divide-y divide-line">
      {#each shown as dlc (dlc.appid)}
        <DlcRow {dlc}>
          {#if installed}
            <span
              class={[
                'chip whitespace-nowrap',
                dlc.state === 'missing' ? 'text-subtle' : 'border-success/40 text-success',
              ]}
              title={dlc.state === 'included' ? t('dlc.includedHelp') : undefined}
            >
              {t(`dlc.state.${dlc.state}`)}
            </span>
            {#if dlc.state === 'missing' || dlc.marked}
              <button
                class="btn btn-sm btn-ghost whitespace-nowrap"
                title={t(dlc.marked ? 'dlc.unmarkHelp' : 'dlc.markHelp')}
                onclick={() => setInstalled(dlc, !dlc.marked)}
              >
                {t(dlc.marked ? 'dlc.unmark' : 'dlc.mark')}
              </button>
            {/if}
          {/if}
          {#if dlc.state === 'missing'}
            <button class="btn btn-sm whitespace-nowrap" onclick={() => onsearch(dlc)}>
              <Icon name="search" size={14} />
              {t('dlc.search')}
            </button>
          {/if}
        </DlcRow>
      {/each}
      {#if hidden > 0}
        <li>
          <button class="w-full px-3 py-2 text-left text-xs text-muted hover:text-fg" onclick={() => (showAll = true)}>
            {t('dlc.showAll', { count: hidden })}
          </button>
        </li>
      {:else if found.others > 0}
        <li class="px-3 py-2 text-xs text-muted">{t('dlc.others', { count: found.others })}</li>
      {/if}
    </ul>
  </section>
{/if}
