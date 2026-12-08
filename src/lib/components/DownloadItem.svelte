<script lang="ts">
  import type { Snippet } from 'svelte';

  import { resolve } from '$app/paths';
  import type { Download, DownloadState } from '$lib/api';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { formatBytes, formatDuration, formatSpeed } from '$lib/utils/format';

  import Cover from './Cover.svelte';
  import Icon from './Icon.svelte';
  import ProtectionChip from './ProtectionChip.svelte';
  import RiskBadges from './RiskBadges.svelte';

  interface Props {
    download: Download;
    /** Show the game cover and title (Downloads tab). */
    showGame?: boolean;
    actions?: Snippet;
  }

  let { download, showGame = true, actions }: Props = $props();

  let expanded = $state(false);

  const barColors: Partial<Record<DownloadState, string>> = {
    completed: 'bg-success',
    error: 'bg-danger',
    blocked: 'bg-danger',
    missing: 'bg-danger',
    paused: 'bg-subtle',
    stalled: 'bg-warning',
  };

  const percent = $derived(Math.round(download.progress * 1000) / 10);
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
              download.state === 'completed'
                ? 'bg-success/15 text-success'
                : ['error', 'blocked', 'missing'].includes(download.state)
                  ? 'bg-danger/15 text-danger'
                  : 'bg-accent/15 text-accent-strong',
            ]}
          >
            {t(`downloadState.${download.state}`)}
          </span>
          {@render actions?.()}
        </div>
      </div>

      <div class="mt-3 h-2 overflow-hidden rounded-full bg-elevated">
        <div
          class={['h-full rounded-full transition-[width] duration-500', barColors[download.state] ?? 'bg-accent']}
          style:width="{percent}%"
        ></div>
      </div>
      <div class="mt-1.5 flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted tabular-nums">
        <span>{percent} %</span>
        <span>{formatBytes(download.totalSize, getLocale())}</span>
        {#if download.state === 'downloading'}
          <span class="inline-flex items-center gap-1"
            ><Icon name="downloads" size={12} />{formatSpeed(download.downloadSpeed, getLocale())}</span
          >
          <span class="inline-flex items-center gap-1"
            ><Icon name="clock" size={12} />{formatDuration(download.etaSeconds)}</span
          >
        {/if}
        {#if hasFindings}
          <button class="inline-flex items-center gap-1 text-warning hover:underline" onclick={() => (expanded = !expanded)}>
            <Icon name="shield" size={12} />
            {t('downloads.excluded', { count: download.excludedFiles.length })}
          </button>
        {/if}
      </div>
      {#if download.error}
        <p class="mt-2 text-sm text-danger">{download.error}</p>
      {/if}
      {#if expanded && hasFindings}
        <div class="mt-3">
          <RiskBadges flags={download.fileFindings} detailed />
        </div>
      {/if}
    </div>
  </div>
</div>
