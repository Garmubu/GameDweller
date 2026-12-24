<script lang="ts">
  import type { Snippet } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';

  import { resolve } from '$app/paths';
  import Cover from '$lib/components/Cover.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import ProtectionChip from '$lib/components/ProtectionChip.svelte';
  import SortButton from '$lib/components/SortButton.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import {
    DOWNLOAD_COLUMNS,
    type DownloadColumn,
    type DownloadGroup,
    type DownloadRow,
    type DownloadSort,
    formatProgress,
    formatRate,
    formatRatio,
    formatSwarm,
    formatTimeLeft,
    nextSort,
    sortRows,
  } from '$lib/utils/downloads';
  import { formatBytes } from '$lib/utils/format';

  import DownloadDetails from './DownloadDetails.svelte';

  interface Props {
    rows: DownloadRow[];
    sort: DownloadSort;
    onsort: (sort: DownloadSort) => void;
    /** Buttons of a row. */
    actions: Snippet<[DownloadRow]>;
  }

  let { rows, sort, onsort, actions }: Props = $props();

  /** Downloads whose details are shown. */
  const opened = new SvelteSet<number>();
  const sorted = $derived(sortRows(rows, sort, (state) => t(`downloadState.${state}`), getLocale()));

  /** In a narrow window, the upload speed goes under the other one, then the least useful columns go. */
  const columnClass: Partial<Record<DownloadColumn, string>> = {
    name: 'w-full',
    size: 'text-right hidden @4xl:table-cell',
    seeds: 'text-right',
    peers: 'text-right',
    downloadSpeed: 'text-right',
    uploadSpeed: 'text-right hidden @6xl:table-cell',
    timeLeft: 'text-right hidden @4xl:table-cell',
    ratio: 'text-right hidden @4xl:table-cell',
  };
  const cell = 'px-2 py-2.5 whitespace-nowrap tabular-nums';

  const barColors: Partial<Record<DownloadRow['state'], string>> = { waiting: 'bg-subtle', stalled: 'bg-warning' };
  const groupBars: Record<DownloadGroup, string> = {
    downloading: 'bg-accent',
    seeding: 'bg-success',
    completed: 'bg-success',
    paused: 'bg-subtle',
    error: 'bg-danger',
  };
  const groupTags: Record<DownloadGroup, string> = {
    downloading: 'bg-accent/15 text-accent-strong',
    seeding: 'bg-success/15 text-success',
    completed: 'bg-elevated text-muted',
    paused: 'bg-warning/15 text-warning',
    error: 'bg-danger/15 text-danger',
  };

  function toggle(id: number) {
    if (!opened.delete(id)) opened.add(id);
  }

  function clicked(event: MouseEvent, id: number) {
    if (!(event.target as Element).closest('a, button')) toggle(id);
  }
</script>

<div class="@container">
  <div class="card overflow-x-auto">
    <table class="w-full text-[13px]">
      <thead class="border-b border-line bg-elevated/50 text-left text-[11px] tracking-wide text-subtle uppercase">
        <tr>
          {#each DOWNLOAD_COLUMNS as column (column)}
            <th
              class={['px-2 py-2 font-semibold whitespace-nowrap first:pl-3', columnClass[column]]}
              aria-sort={sort.column === column ? (sort.descending ? 'descending' : 'ascending') : 'none'}
            >
              <SortButton
                label={t(`downloads.columns.${column}`)}
                title={column === 'seeds' || column === 'peers' ? t(`downloads.${column}Hint`) : undefined}
                active={sort.column === column}
                descending={sort.descending}
                onclick={() => onsort(nextSort(sort, column))}
              />
            </th>
          {/each}
          <th class="px-2 py-2"></th>
        </tr>
      </thead>
      {#each sorted as row (row.download.id)}
        {@const { download } = row}
        {@const open = opened.has(download.id)}
        <tbody class="border-t border-line first-of-type:border-t-0">
          <!-- The button of the row does the same from the keyboard. -->
          <tr class="cursor-pointer hover:bg-hover/60" onclick={(event) => clicked(event, download.id)}>
            <td class="w-full max-w-0 py-2.5 pr-2 pl-3">
              <div class="flex items-center gap-2.5">
                <button
                  class="shrink-0 rounded p-0.5 text-subtle hover:text-fg"
                  onclick={() => toggle(download.id)}
                  aria-expanded={open}
                  aria-label={t('downloads.details')}
                  title={t('downloads.details')}
                >
                  <Icon name="chevronRight" size={14} class={open ? 'rotate-90' : ''} />
                </button>
                <Cover
                  sources={[download.gameCover]}
                  alt=""
                  class="hidden h-11 w-8 shrink-0 rounded @3xl:block"
                />
                <div class="min-w-0">
                  <a
                    class="block truncate font-semibold hover:text-accent-strong"
                    href={resolve('/library/[id]', { id: String(download.gameId) })}
                    title={download.gameTitle}>{download.gameTitle}</a
                  >
                  <div class="flex items-center gap-1.5">
                    <span class="truncate text-xs text-muted" title={download.releaseTitle}>{download.releaseTitle}</span>
                    {#if download.protection}<ProtectionChip protection={download.protection} />{/if}
                    {#if download.fileFindings.length > 0}
                      <span
                        class="shrink-0 text-warning"
                        title={t('downloads.excluded', { count: download.excludedFiles.length })}
                      >
                        <Icon name="shield" size={12} />
                      </span>
                    {/if}
                  </div>
                </div>
              </div>
            </td>
            <td class={[cell, columnClass.size]}>{formatBytes(row.size, getLocale())}</td>
            <td class={cell}>
              <div class="flex items-center gap-2">
                <div class="h-1.5 w-14 overflow-hidden rounded-full bg-elevated">
                  <div
                    class={['h-full rounded-full transition-[width] duration-500', barColors[row.state] ?? groupBars[row.group]]}
                    style:width="{row.progress * 100}%"
                  ></div>
                </div>
                <span class="w-11 text-right text-xs text-muted">{formatProgress(row.progress, getLocale())}</span>
              </div>
            </td>
            <td class={cell}>
              <span class={['rounded-md px-1.5 py-0.5 text-[11px] font-semibold', groupTags[row.group]]}>
                {t(`downloadState.${row.state}`)}
              </span>
              {#if row.state === 'waiting' && row.torrent?.rank}
                <div class="mt-0.5 text-[11px] text-subtle">{t('downloads.rank', { rank: row.torrent.rank })}</div>
              {/if}
            </td>
            <td class={[cell, columnClass.seeds]}>{formatSwarm(row.seeds, row.swarmSeeds)}</td>
            <td class={[cell, columnClass.peers]}>{formatSwarm(row.peers, row.swarmPeers)}</td>
            <td class={[cell, columnClass.downloadSpeed]}>
              {formatRate(row.downloadSpeed, getLocale())}
              {#if row.uploadSpeed}
                <div class="text-[11px] text-subtle @6xl:hidden">↑ {formatRate(row.uploadSpeed, getLocale())}</div>
              {/if}
            </td>
            <td class={[cell, columnClass.uploadSpeed]}>{formatRate(row.uploadSpeed, getLocale())}</td>
            <td class={[cell, columnClass.timeLeft]}>{formatTimeLeft(row)}</td>
            <td class={[cell, columnClass.ratio]}>{formatRatio(row.ratio, getLocale())}</td>
            <td class="py-2.5 pr-2 pl-1">
              <div class="flex justify-end">{@render actions(row)}</div>
            </td>
          </tr>
          {#if row.error || row.warning}
            <tr>
              <td colspan={DOWNLOAD_COLUMNS.length + 1} class="px-3 pb-2.5 text-xs">
                {#if row.error}
                  <p class="text-danger">{row.error}</p>
                {:else}
                  <p class="text-warning">{t('downloads.nobodyFound', { error: row.warning ?? '' })}</p>
                {/if}
              </td>
            </tr>
          {/if}
          {#if open}
            <tr>
              <td colspan={DOWNLOAD_COLUMNS.length + 1} class="border-t border-line bg-bg/40 px-4 py-3">
                <DownloadDetails {row} />
              </td>
            </tr>
          {/if}
        </tbody>
      {:else}
        <tbody>
          <tr>
            <td colspan={DOWNLOAD_COLUMNS.length + 1} class="px-4 py-8 text-center text-sm text-muted">
              {t('downloads.noneHere')}
            </td>
          </tr>
        </tbody>
      {/each}
    </table>
  </div>
</div>
