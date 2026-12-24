<script lang="ts">
  import { onMount } from 'svelte';

  import { type GameUpdate, type GameUpdates, type Release, updatesApi } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import Toggle from '$lib/components/Toggle.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { formatBytes, formatDateTime } from '$lib/utils/format';
  import { versionLabel } from '$lib/utils/releases';

  /** Newer versions of an installed game. */
  interface Props {
    gameId: number;
    /** Installed version, as shown. */
    installed: string | null;
    /** Releases already sent to the torrent client. */
    downloaded: number[];
    /** A release is being sent. */
    busy: boolean;
    ondownload: (release: Release) => void;
  }

  let { gameId, installed, downloaded, busy, ondownload }: Props = $props();

  /** Releases shown before the user asks for the others. */
  const SHOWN = 5;

  let found = $state<GameUpdates | null>(null);
  let checking = $state(false);
  let showAll = $state(false);

  const proposed = $derived(found?.updates.filter((update) => !update.ignored) ?? []);
  const ignored = $derived(found?.updates.filter((update) => update.ignored) ?? []);
  const newest = $derived(proposed[0] ?? null);
  const shown = $derived(showAll ? proposed : proposed.slice(0, SHOWN));

  async function load(id: number) {
    try {
      found = await updatesApi.forGame(id);
    } catch {
      found = null;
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

  async function check() {
    checking = true;
    try {
      const result = await updatesApi.check(gameId);
      if (!result.version) {
        const { unanswered } = result;
        notify('info', unanswered > 0 ? t('update.noneUnanswered', { count: unanswered }) : t('update.none'));
      }
      await load(gameId);
    } catch (error) {
      notifyError(error);
    } finally {
      checking = false;
    }
  }

  async function setIgnored(update: GameUpdate, value: boolean) {
    try {
      await updatesApi.setIgnored(gameId, update.version, update.build, value);
      await load(gameId);
    } catch (error) {
      notifyError(error);
    }
  }

  async function setWatched(watched: boolean) {
    try {
      await updatesApi.setWatched(gameId, watched);
      await load(gameId);
    } catch (error) {
      notifyError(error);
    }
  }
</script>

{#if found}
  <section>
    <div class="mb-2 flex flex-wrap items-center justify-between gap-3">
      <h2 class="label mb-0">{t('update.section')}</h2>
      <div class="flex items-center gap-4">
        <span class="flex items-center gap-2 text-xs text-muted">
          <Toggle checked={found.watched} label={t('update.watch')} onchange={setWatched} />
          {t('update.watch')}
        </span>
        <button class="btn btn-sm" onclick={check} disabled={checking || !found.comparable}>
          {#if checking}<Spinner size={13} />{:else}<Icon name="refresh" size={14} />{/if}
          {t('update.checkNow')}
        </button>
      </div>
    </div>
    <div class="card divide-y divide-line text-sm">
      <div class="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
        {#if !found.comparable}
          <p class="text-muted">{t('update.versionNeeded')}</p>
        {:else if newest}
          <p class="font-medium">
            {t('update.summary', { installed: installed ?? '', version: versionLabel(newest) ?? '' })}
            {#if !newest.confirmed}
              <span class="chip ml-1 border-warning/40 text-warning" title={t('update.toConfirmHelp')}>
                {t('update.toConfirm')}
              </span>
            {/if}
          </p>
          <button class="btn btn-sm btn-ghost" onclick={() => newest && setIgnored(newest, true)}>
            {t('update.ignore')}
          </button>
        {:else}
          <p class="text-muted">
            {found.checkedAt
              ? t('update.upToDate', { date: formatDateTime(found.checkedAt, getLocale()) })
              : t('update.notChecked')}
          </p>
        {/if}
      </div>
      {#each shown as update (update.release.id)}
        <div class="flex items-center gap-3 px-4 py-2.5">
          <div class="min-w-0 flex-1">
            <p class="truncate" title={update.release.title}>{update.release.title}</p>
            <p class="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted">
              <span class="chip">{versionLabel(update) ?? '—'}</span>
              {#if update.release.releaseType}
                <span class="chip">{t(`releaseType.${update.release.releaseType}`)}</span>
              {/if}
              <span>{update.release.indexerName ?? '—'}</span>
              <span>{formatBytes(update.release.size, getLocale())}</span>
              <span>{t('downloads.seedsCount', { count: String(update.release.seeders ?? 0) })}</span>
            </p>
          </div>
          <button
            class="btn btn-primary btn-sm whitespace-nowrap"
            disabled={busy || !update.release.hasDownload || downloaded.includes(update.release.id)}
            onclick={() => ondownload(update.release)}
          >
            <Icon name="downloads" size={14} />
            {downloaded.includes(update.release.id) ? t('update.downloaded') : t('search.download')}
          </button>
        </div>
      {/each}
      {#if proposed.length > SHOWN && !showAll}
        <button class="w-full px-4 py-2 text-left text-xs text-muted hover:text-fg" onclick={() => (showAll = true)}>
          {t('update.showAll', { count: proposed.length - SHOWN })}
        </button>
      {/if}
      {#if ignored.length > 0}
        <div class="flex flex-wrap items-center gap-2 px-4 py-2.5 text-xs text-muted">
          {t('update.ignoredVersions')}
          {#each [...new Map(ignored.map((update) => [versionLabel(update), update])).values()] as update (update.release.id)}
            <button class="chip hover:text-fg" title={t('update.restore')} onclick={() => setIgnored(update, false)}>
              {versionLabel(update)} ×
            </button>
          {/each}
        </div>
      {/if}
    </div>
  </section>
{/if}
