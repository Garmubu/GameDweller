<script lang="ts">
  import { downloadsApi, type TorrentFile, type Tracker } from '$lib/api';
  import LoadingState from '$lib/components/LoadingState.svelte';
  import RiskBadges from '$lib/components/RiskBadges.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { type DownloadRow, formatRatio, formatTimeLeft } from '$lib/utils/downloads';
  import { errorMessage } from '$lib/utils/errors';
  import { formatBytes, formatDateTime } from '$lib/utils/format';

  interface Props {
    row: DownloadRow;
  }

  let { row }: Props = $props();

  const TABS = ['general', 'files', 'trackers'] as const;
  /** The trackers change, and the files of a magnet link come later. */
  const REFRESH_MS = 10_000;

  let tab = $state<(typeof TABS)[number]>('general');
  let files = $state<TorrentFile[] | null>(null);
  let trackers = $state<Tracker[] | null>(null);
  let error = $state<string | null>(null);

  const id = $derived(row.download.id);
  const general = $derived.by(() => {
    const { download, torrent } = row;
    const bytes = (value: number | null) => formatBytes(value, getLocale());
    const date = (value: number | null | undefined) => (value ? formatDateTime(value, getLocale()) : null);
    const received = (row.size ?? 0) * row.progress;
    return [
      ['release', download.releaseTitle],
      ['received', row.unfinished ? t('downloads.amountOf', { done: bytes(received), size: bytes(row.size) }) : bytes(row.size)],
      ['sent', torrent ? bytes(torrent.uploaded) : null],
      ['ratioLabel', row.ratio === null ? null : formatRatio(row.ratio, getLocale())],
      ['timeLeft', row.unfinished && row.running ? formatTimeLeft(row) : null],
      ['added', date(torrent?.addedAt ?? download.createdAt)],
      ['completedAt', date(torrent?.finishedAt ?? download.completedAt)],
      ['folder', torrent?.folder ?? download.savePath],
      ['indexer', download.indexer],
      ['tracker', torrent ? (torrent.private ? t('downloads.private') : t('downloads.public')) : null],
    ].filter((entry): entry is [string, string] => Boolean(entry[1]));
  });

  $effect(() => {
    const shown = tab;
    const download = id;
    if (shown === 'general') return;
    let current = true;
    error = null;
    const load = async () => {
      if (shown === 'files' && files?.length) return;
      try {
        if (shown === 'files') {
          const list = await downloadsApi.files(download);
          if (current) files = list;
        } else {
          const list = await downloadsApi.trackers(download);
          if (current) trackers = list;
        }
        if (current) error = null;
      } catch (err) {
        if (current) error = errorMessage(err);
      }
    };
    void load();
    const timer = setInterval(() => void load(), REFRESH_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  });

  const stateColors = { working: 'text-success', waiting: 'text-muted', error: 'text-danger' };
</script>

{#snippet heading(label: string, right = false)}
  <th class={['pb-1.5 font-semibold', right && 'pl-4 text-right']}>{label}</th>
{/snippet}

<div class="mb-3 flex gap-1.5" role="tablist">
  {#each TABS as name (name)}
    <button
      class={['chip px-3 py-1', tab === name ? 'border-accent text-fg' : 'hover:text-fg']}
      role="tab"
      aria-selected={tab === name}
      onclick={() => (tab = name)}
    >
      {t(`downloads.tabs.${name}`)}
    </button>
  {/each}
</div>

{#if tab === 'general'}
  <dl class="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1 text-xs">
    {#each general as [label, value] (label)}
      <dt class="text-subtle">{t(`downloads.${label}`)}</dt>
      <dd class="break-all">{value}</dd>
    {/each}
  </dl>
  {#if row.download.fileFindings.length > 0}
    <div class="mt-3">
      <p class="mb-1.5 text-xs text-warning">
        {t('downloads.excluded', { count: row.download.excludedFiles.length })}
      </p>
      <RiskBadges flags={row.download.fileFindings} detailed />
    </div>
  {/if}
{:else if error || (tab === 'files' ? files : trackers) === null}
  <LoadingState {error} />
{:else if tab === 'files'}
  {#if files?.length}
    <div class="max-h-72 overflow-y-auto">
      <table class="w-full text-xs">
        <thead class="text-left text-[11px] text-subtle">
          <tr>
            {@render heading(t('downloads.columns.name'))}
            {@render heading(t('downloads.columns.size'), true)}
          </tr>
        </thead>
        <tbody>
          {#each files as file (file.index)}
            <tr>
              <td class={['py-0.5 break-all', file.priority === 0 && 'text-subtle']}>
                {file.name}
                {#if file.priority === 0}<span class="ml-1.5 text-warning">{t('downloads.leftOut')}</span>{/if}
              </td>
              <td class="py-0.5 pl-4 text-right whitespace-nowrap tabular-nums">{formatBytes(file.size, getLocale())}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {:else}
    <p class="text-xs text-muted">{t('downloads.filesUnknown')}</p>
  {/if}
{:else if trackers?.length}
  <table class="w-full text-xs">
    <thead class="text-left text-[11px] text-subtle">
      <tr>
        {@render heading(t('downloads.address'))}
        {@render heading(t('downloads.columns.state'))}
        {@render heading(t('downloads.columns.seeds'), true)}
        {@render heading(t('downloads.columns.peers'), true)}
      </tr>
    </thead>
    <tbody>
      {#each trackers as tracker, index (index)}
        <tr class="align-top">
          <td class="py-0.5 pr-4 break-all">{tracker.site}</td>
          <td class="py-0.5">
            {#if tracker.state}
              <span class={stateColors[tracker.state]}>{t(`downloads.trackerState.${tracker.state}`)}</span>
            {:else}—{/if}
            {#if tracker.message}<div class="break-words text-muted">{tracker.message}</div>{/if}
          </td>
          <td class="py-0.5 pl-4 text-right tabular-nums">{tracker.seeds ?? '—'}</td>
          <td class="py-0.5 pl-4 text-right tabular-nums">{tracker.peers ?? '—'}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{:else}
  <p class="text-xs text-muted">{t('downloads.noTracker')}</p>
{/if}
