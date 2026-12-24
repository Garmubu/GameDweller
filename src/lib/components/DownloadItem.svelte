<script lang="ts">
  import type { Snippet } from 'svelte';

  import type { Download, DownloadState } from '$lib/api';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { downloadRow, formatProgress, formatRate, formatSwarm, formatTimeLeft } from '$lib/utils/downloads';
  import { formatBytes } from '$lib/utils/format';

  import Icon from './Icon.svelte';
  import ProtectionChip from './ProtectionChip.svelte';
  import RiskBadges from './RiskBadges.svelte';

  interface Props {
    download: Download;
    /** Actions on the download. */
    children?: Snippet;
  }

  let { download, children }: Props = $props();

  let expanded = $state(false);

  const barColors: Partial<Record<DownloadState, string>> = {
    completed: 'bg-success',
    error: 'bg-danger',
    blocked: 'bg-danger',
    missing: 'bg-danger',
    paused: 'bg-subtle',
    stalled: 'bg-warning',
  };

  const row = $derived(downloadRow(download));
</script>

<!-- A download on the page of its game. -->
<div class="card p-4">
  <div class="flex flex-wrap items-start justify-between gap-3">
    <div class="flex min-w-0 items-center gap-2">
      <div class="truncate text-sm text-muted" title={download.releaseTitle}>{download.releaseTitle}</div>
      {#if download.protection}<ProtectionChip protection={download.protection} />{/if}
    </div>
    <span
      class={[
        'rounded-md px-2 py-0.5 text-[11px] font-semibold uppercase',
        row.group === 'completed'
          ? 'bg-success/15 text-success'
          : row.group === 'error'
            ? 'bg-danger/15 text-danger'
            : 'bg-accent/15 text-accent-strong',
      ]}
    >
      {t(`downloadState.${download.state}`)}
    </span>
  </div>

  <div class="mt-3 h-2 overflow-hidden rounded-full bg-elevated">
    <div
      class={['h-full rounded-full transition-[width] duration-500', barColors[download.state] ?? 'bg-accent']}
      style:width="{row.progress * 100}%"
    ></div>
  </div>
  <div class="mt-1.5 flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted tabular-nums">
    <span>{formatProgress(row.progress, getLocale())}</span>
    <span>{formatBytes(row.size, getLocale())}</span>
    {#if download.state === 'downloading'}
      <span class="inline-flex items-center gap-1"
        ><Icon name="downloads" size={12} />{formatRate(row.downloadSpeed, getLocale())}</span
      >
      <span class="inline-flex items-center gap-1"><Icon name="clock" size={12} />{formatTimeLeft(row)}</span>
    {/if}
    {#if row.seeds !== null}
      <span title={t('downloads.seedsHint')}>
        {t('downloads.seedsCount', { count: formatSwarm(row.seeds, row.swarmSeeds) })}
      </span>
    {/if}
    {#if row.peers !== null}
      <span title={t('downloads.peersHint')}>
        {t('downloads.peersCount', { count: formatSwarm(row.peers, row.swarmPeers) })}
      </span>
    {/if}
    {#if download.fileFindings.length > 0}
      <button class="inline-flex items-center gap-1 text-warning hover:underline" onclick={() => (expanded = !expanded)}>
        <Icon name="shield" size={12} />
        {t('downloads.excluded', { count: download.excludedFiles.length })}
      </button>
    {/if}
  </div>
  {#if download.error}
    <p class="mt-2 text-sm text-danger">{download.error}</p>
  {/if}
  {#if expanded}
    <div class="mt-3">
      <RiskBadges flags={download.fileFindings} detailed />
    </div>
  {/if}
  <div class="mt-3 flex flex-wrap gap-2 empty:hidden">{@render children?.()}</div>
</div>
