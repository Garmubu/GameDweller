<script lang="ts">
  import type { Snippet } from 'svelte';

  import { resolve } from '$app/paths';
  import type { BuiltinTorrent, Download, DownloadState } from '$lib/api';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { builtinShown } from '$lib/utils/downloads';
  import { formatBytes, formatDateTime, formatDuration, formatSpeed } from '$lib/utils/format';

  import Cover from './Cover.svelte';
  import Icon from './Icon.svelte';
  import ProtectionChip from './ProtectionChip.svelte';
  import RiskBadges from './RiskBadges.svelte';

  interface Props {
    download: Download;
    /** Show the game cover and title (Downloads tab). */
    showGame?: boolean;
    actions?: Snippet;
    /** Its torrent in the integrated client, when it has one. */
    torrent?: BuiltinTorrent;
  }

  let { download, showGame = true, actions, torrent }: Props = $props();

  let expanded = $state(false);
  let detailed = $state(false);

  const barColors: Partial<Record<DownloadState | 'waiting' | 'seeding', string>> = {
    completed: 'bg-success',
    seeding: 'bg-success',
    waiting: 'bg-subtle',
    error: 'bg-danger',
    blocked: 'bg-danger',
    missing: 'bg-danger',
    paused: 'bg-subtle',
    stalled: 'bg-warning',
  };

  const shown = $derived(builtinShown(download, torrent));
  const percent = $derived(Math.round(shown.progress * 1000) / 10);
  const failed = $derived(['error', 'blocked', 'missing'].includes(shown.state));
  const done = $derived(shown.state === 'completed' || shown.state === 'seeding');
  const hasFindings = $derived(download.fileFindings.length > 0);
</script>

<div class="card p-4">
  <div class="flex items-start gap-4">
    {#if showGame}
      <a href={resolve('/library/[id]', { id: String(download.gameId) })} class="shrink-0">
        <Cover sources={[download.gameCover]} alt={download.gameTitle} class="h-20 w-14 rounded-lg" />
      </a>
    {/if}
    <div class="min-w-0 flex-1">
      <div class="flex flex-wrap items-start justify-between gap-3">
        <div class="min-w-0">
          {#if showGame}
            <a
              class="font-semibold hover:text-accent-strong"
              href={resolve('/library/[id]', { id: String(download.gameId) })}>{download.gameTitle}</a
            >
          {/if}
          <div class="flex min-w-0 items-center gap-2">
            <div class="truncate text-sm text-muted" title={download.releaseTitle}>{download.releaseTitle}</div>
            {#if download.protection}<ProtectionChip protection={download.protection} />{/if}
          </div>
        </div>
        <div class="flex items-center gap-2">
          <span
            class={[
              'rounded-md px-2 py-0.5 text-[11px] font-semibold uppercase',
              done
                ? 'bg-success/15 text-success'
                : failed
                  ? 'bg-danger/15 text-danger'
                  : 'bg-accent/15 text-accent-strong',
            ]}
          >
            {t(`downloadState.${shown.state}`)}{#if torrent?.rank && shown.state === 'waiting'}
              &nbsp;· {t('downloads.rank', { rank: torrent.rank })}{/if}
          </span>
          {@render actions?.()}
        </div>
      </div>

      <div class="mt-3 h-2 overflow-hidden rounded-full bg-elevated">
        <div
          class={['h-full rounded-full transition-[width] duration-500', barColors[shown.state] ?? 'bg-accent']}
          style:width="{percent}%"
        ></div>
      </div>
      <div class="mt-1.5 flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted tabular-nums">
        <span>{percent} %</span>
        {#if torrent && !done}
          <span>{formatBytes(torrent.done, getLocale())} / {formatBytes(torrent.size, getLocale())}</span>
        {:else}
          <span>{formatBytes(torrent?.size ?? download.totalSize, getLocale())}</span>
        {/if}
        {#if shown.state === 'downloading'}
          <span class="inline-flex items-center gap-1"
            ><Icon name="downloads" size={12} />{formatSpeed(
              torrent?.downloadSpeed ?? download.downloadSpeed,
              getLocale(),
            )}</span
          >
          <span class="inline-flex items-center gap-1"
            ><Icon name="clock" size={12} />{formatDuration(torrent ? torrent.etaSeconds : download.etaSeconds)}</span
          >
        {/if}
        {#if torrent}
          <span>{t('downloads.sentAmount', { size: formatBytes(torrent.uploaded, getLocale()) })}</span>
          {#if shown.state === 'seeding'}
            <span>↑ {formatSpeed(torrent.uploadSpeed, getLocale())}</span>
          {/if}
          <span>{t('downloads.ratio', { ratio: torrent.ratio.toLocaleString(getLocale(), { maximumFractionDigits: 2 }) })}</span>
          <span>{t('downloads.peers', { connected: torrent.peersConnected, known: torrent.peersKnown })}</span>
          <button class="hover:underline" type="button" onclick={() => (detailed = !detailed)}>
            {t('downloads.details')}
          </button>
        {/if}
        {#if hasFindings}
          <button class="inline-flex items-center gap-1 text-warning hover:underline" onclick={() => (expanded = !expanded)}>
            <Icon name="shield" size={12} />
            {t('downloads.excluded', { count: download.excludedFiles.length })}
          </button>
        {/if}
      </div>
      {#if download.error || torrent?.error}
        <p class="mt-2 text-sm text-danger">{download.error ?? torrent?.error}</p>
      {/if}
      {#if detailed && torrent}
        <dl class="mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-xs">
          <dt class="text-subtle">{t('downloads.added')}</dt>
          <dd>{formatDateTime(torrent.addedAt, getLocale())}</dd>
          {#if torrent.finishedAt}
            <dt class="text-subtle">{t('downloads.completedAt')}</dt>
            <dd>{formatDateTime(torrent.finishedAt, getLocale())}</dd>
          {/if}
          <dt class="text-subtle">{t('downloads.folder')}</dt>
          <dd class="font-mono break-all">{torrent.folder}</dd>
          {#if download.indexer}
            <dt class="text-subtle">{t('downloads.indexer')}</dt>
            <dd>{download.indexer}</dd>
          {/if}
          <dt class="text-subtle">{t('downloads.tracker')}</dt>
          <dd>{torrent.private ? t('downloads.private') : t('downloads.public')}</dd>
        </dl>
      {/if}
      {#if expanded && hasFindings}
        <div class="mt-3">
          <RiskBadges flags={download.fileFindings} detailed />
        </div>
      {/if}
    </div>
  </div>
</div>
