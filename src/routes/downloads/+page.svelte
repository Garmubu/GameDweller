<script lang="ts">
  import { onMount } from 'svelte';

  import { resolve } from '$app/paths';
  import {
    type BuiltinAction,
    type BuiltinOverview,
    type BuiltinTorrent,
    type Download,
    downloadsApi,
  } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import DownloadsTable from '$lib/components/downloads/DownloadsTable.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon, { type IconName } from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';
  import {
    builtinActions,
    DOWNLOAD_COLUMNS,
    DOWNLOAD_GROUPS,
    type DownloadGroup,
    downloadRow,
    type DownloadRow,
    type DownloadSort,
    formatRate,
    hasSharedFiles,
  } from '$lib/utils/downloads';
  import { errorMessage } from '$lib/utils/errors';
  import { formatBytes } from '$lib/utils/format';
  import { readPreference, writePreference } from '$lib/utils/preferences';

  const SORT_PREFERENCE = 'downloads.sort';
  /** What can be asked of a torrent of the integrated client. */
  const ACTIONS: [BuiltinAction, IconName][] = [
    ['pause', 'pause'],
    ['resume', 'play'],
    ['downloadNow', 'downloads'],
    ['share', 'refresh'],
    ['stopSharing', 'stop'],
  ];

  let downloads = $state<Download[] | null>(null);
  let error = $state<string | null>(null);
  let toRemove = $state<Download | null>(null);
  let removeFromClient = $state(true);
  let deleteFiles = $state(false);
  let removing = $state(false);
  let builtin = $state<BuiltinOverview | null>(null);
  let shared = $state<DownloadRow | null>(null);
  let deletingShared = $state(false);
  let filter = $state<DownloadGroup | 'all'>('all');
  let sort = $state<DownloadSort>(storedSort());

  const rows = $derived.by(() => {
    const torrents = new Map(builtin?.torrents.map((torrent) => [torrent.infoHash, torrent]));
    return (downloads ?? []).map((download) =>
      downloadRow(download, download.integrated ? torrents.get(download.clientHash ?? '') : undefined),
    );
  });
  const counts = $derived(countBy(rows));
  const shown = $derived(filter === 'all' ? rows : rows.filter((row) => row.group === filter));
  const freeable = $derived(rows.filter(hasSharedFiles).reduce((sum, row) => sum + (row.size ?? 0), 0));

  function countBy(list: DownloadRow[]): Record<DownloadGroup, number> {
    const result = { downloading: 0, seeding: 0, paused: 0, completed: 0, error: 0 };
    for (const row of list) result[row.group] += 1;
    return result;
  }

  /** Total of a speed, `null` when no torrent client tells it. */
  function total(speed: 'downloadSpeed' | 'uploadSpeed'): number | null {
    const known = rows.map((row) => row[speed]).filter((value) => value !== null);
    return known.length > 0 ? known.reduce((sum, value) => sum + value, 0) : null;
  }

  function storedSort(): DownloadSort {
    const stored = readPreference(SORT_PREFERENCE, { column: '', descending: false });
    const column = DOWNLOAD_COLUMNS.find((name) => name === stored.column) ?? null;
    return { column, descending: column !== null && stored.descending };
  }

  function changeSort(next: DownloadSort) {
    sort = next;
    writePreference(SORT_PREFERENCE, { column: next.column ?? '', descending: next.descending });
  }

  async function load() {
    try {
      downloads = await downloadsApi.list();
      error = null;
    } catch (err) {
      error = errorMessage(err);
    }
  }

  /** Speeds, ratios and peers of the integrated client change all the time. */
  async function refresh() {
    if (!downloads?.some((download) => download.integrated)) return;
    try {
      builtin = await downloadsApi.builtin();
    } catch (err) {
      error = errorMessage(err);
    }
  }

  async function act(torrent: BuiltinTorrent, action: BuiltinAction) {
    try {
      await downloadsApi.builtinAction(torrent.infoHash, action);
      await refresh();
    } catch (err) {
      notifyError(err);
    }
  }

  async function deleteShared() {
    if (!shared) return;
    deletingShared = true;
    try {
      await downloadsApi.deleteSharedFiles(shared.download.id);
      shared = null;
      await refresh();
    } catch (err) {
      notifyError(err);
    } finally {
      deletingShared = false;
    }
  }

  function askRemoval(download: Download) {
    toRemove = download;
    removeFromClient = true;
    deleteFiles = false;
  }

  async function remove() {
    if (!toRemove) return;
    removing = true;
    try {
      await downloadsApi.remove(toRemove.id, removeFromClient, removeFromClient && deleteFiles);
      toRemove = null;
      await load();
    } catch (err) {
      notifyError(err);
    } finally {
      removing = false;
    }
  }

  onMount(() => {
    void load().then(refresh);
    const timer = setInterval(() => void refresh(), 2000);
    const unlisten = onEvent('downloads-changed', (list) => {
      if (list) {
        downloads = list;
      } else {
        void load();
      }
    });
    return () => {
      clearInterval(timer);
      unlisten();
    };
  });
</script>

<div class="mx-auto max-w-[92rem] px-8 py-7">
  <PageHeader title={t('downloads.title')} subtitle={t('downloads.subtitle')} />

  {#if error}
    <EmptyState icon="alert" title={t('errors.generic')} description={error}>
      <button class="btn" onclick={load}>{t('common.retry')}</button>
    </EmptyState>
  {:else if downloads === null}
    <div class="flex justify-center py-20"><Spinner size={26} /></div>
  {:else if downloads.length === 0}
    <EmptyState icon="downloads" title={t('downloads.empty')} description={t('downloads.emptyHint')}>
      <a class="btn btn-primary" href={resolve('/library')}>
        <Icon name="library" size={16} />
        {t('nav.library')}
      </a>
    </EmptyState>
  {:else}
    {#snippet iconButton(icon: IconName, label: string, onclick: () => void, danger = false)}
      <button
        class={['btn btn-ghost px-1.5 py-1.5 text-subtle', danger ? 'hover:text-danger' : 'hover:text-fg']}
        {onclick}
        aria-label={label}
        title={label}
      >
        <Icon name={icon} size={14} />
      </button>
    {/snippet}

    {#snippet actions(row: DownloadRow)}
      {@const torrent = row.torrent}
      {#if torrent}
        {@const can = builtinActions(torrent)}
        {#each ACTIONS as [action, icon] (action)}
          {#if can[action]}
            {@render iconButton(icon, t(`downloads.action.${action}`), () => act(torrent, action))}
          {/if}
        {/each}
      {/if}
      {#if hasSharedFiles(row)}
        {@render iconButton('trash', t('downloads.deleteShared'), () => (shared = row))}
      {/if}
      {@render iconButton('close', t('downloads.remove'), () => askRemoval(row.download), true)}
    {/snippet}

    <div class="mb-3 flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
      <div class="flex flex-wrap gap-1.5">
        {#each ['all', ...DOWNLOAD_GROUPS] as const as group (group)}
          <button
            class={['chip px-3 py-1', filter === group ? 'border-accent text-fg' : 'hover:text-fg']}
            aria-pressed={filter === group}
            onclick={() => (filter = group)}
          >
            {t(`downloads.filter.${group}`)}
            <span class="text-subtle tabular-nums">{group === 'all' ? rows.length : counts[group]}</span>
          </button>
        {/each}
      </div>
      <div class="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted tabular-nums">
        <span>↓ {formatRate(total('downloadSpeed'), getLocale())}</span>
        <span>↑ {formatRate(total('uploadSpeed'), getLocale())}</span>
        {#if builtin?.running}
          <span>
            {builtin.proxy
              ? t('downloads.throughProxy')
              : builtin.port
                ? t('downloads.listening', { port: builtin.port })
                : t('downloads.notListening')}
          </span>
        {/if}
        {#if freeable > 0}
          <span>{t('downloads.freeable', { size: formatBytes(freeable, getLocale()) })}</span>
        {/if}
      </div>
    </div>
    <DownloadsTable rows={shown} {sort} onsort={changeSort} {actions} />
  {/if}
</div>

<ConfirmDialog
  open={toRemove !== null}
  title={t('downloads.removeTitle')}
  message={t('downloads.removeMessage', { title: toRemove?.releaseTitle ?? '' })}
  confirmLabel={t('downloads.remove')}
  danger
  busy={removing}
  onconfirm={remove}
  oncancel={() => (toRemove = null)}
>
  <div class="space-y-2 text-sm">
    {#if !toRemove?.integrated}
      <label class="flex items-center gap-2">
        <input type="checkbox" bind:checked={removeFromClient} />
        {t('downloads.removeFromClient')}
      </label>
    {/if}
    {#if removeFromClient}
      <label class="flex items-center gap-2 text-danger">
        <input type="checkbox" bind:checked={deleteFiles} />
        {t('downloads.deleteFiles')}
      </label>
    {/if}
  </div>
</ConfirmDialog>

<ConfirmDialog
  open={shared !== null}
  title={t('downloads.deleteSharedTitle')}
  message={t('downloads.deleteSharedMessage', {
    title: shared?.download.releaseTitle ?? '',
    size: formatBytes(shared?.size, getLocale()),
  })}
  confirmLabel={t('downloads.deleteShared')}
  danger
  busy={deletingShared}
  onconfirm={deleteShared}
  oncancel={() => (shared = null)}
>
  {#if shared?.torrent?.private}
    <p class="text-sm text-warning">{t('downloads.privateReminder')}</p>
  {/if}
</ConfirmDialog>
