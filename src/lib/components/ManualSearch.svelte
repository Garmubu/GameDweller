<script lang="ts">
  import { onMount, type Snippet, untrack } from 'svelte';

  import { resolve } from '$app/paths';
  import { type DlcInfo, type IndexerOutcome, type Release, searchApi, toApiError } from '$lib/api';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings } from '$lib/stores/settings.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';
  import { formatAge, formatBytes } from '$lib/utils/format';
  import { translateError } from '$lib/utils/errors';
  import {
    isPartialRelease,
    isProtected,
    isUnrelated,
    mayBeDlc,
    type ReleaseSortKey,
    releaseVersion,
    sortReleases,
  } from '$lib/utils/releases';

  import Icon from './Icon.svelte';
  import ProtectionChip from './ProtectionChip.svelte';
  import RiskBadges from './RiskBadges.svelte';
  import SortButton from './SortButton.svelte';
  import Spinner from './Spinner.svelte';

  interface Props {
    gameId: number;
    /** DLC searched instead of the game: its search starts when it is set. */
    dlc?: DlcInfo | null;
    /** Action cell of each row (download button…). */
    actions?: Snippet<[Release]>;
    onsearched?: () => void;
  }

  let { gameId, dlc = $bindable(null), actions, onsearched }: Props = $props();

  let releases = $state<Release[]>([]);
  let outcomes = $state<IndexerOutcome[]>([]);
  let query = $state<string | null>(null);
  let searching = $state(false);
  let error = $state<{ code: string; message: string } | null>(null);
  let showUnrelated = $state(false);
  let sortKey = $state<ReleaseSortKey>('seeders');
  let descending = $state(true);

  const unrelated = $derived((release: Release) => isUnrelated(release, dlc?.appid ?? null));
  const unrelatedCount = $derived(releases.filter(unrelated).length);
  const protectedCount = $derived(releases.filter(isProtected).length);
  const hideProtected = $derived(appState.settings.hideProtectedReleases);
  const visible = $derived(
    sortReleases(
      releases.filter((r) => (showUnrelated || !unrelated(r)) && !(hideProtected && isProtected(r))),
      sortKey,
      descending,
    ),
  );

  async function setHideProtected(hide: boolean) {
    try {
      await saveSettings({ hideProtectedReleases: hide });
    } catch (err) {
      notifyError(err);
    }
  }

  const columns: { key: ReleaseSortKey; label: string; class?: string }[] = [
    { key: 'title', label: 'search.columns.title' },
    { key: 'indexer', label: 'search.columns.indexer' },
    { key: 'size', label: 'search.columns.size', class: 'text-right' },
    { key: 'seeders', label: 'search.columns.seeders', class: 'text-right' },
    { key: 'age', label: 'search.columns.age', class: 'text-right' },
    { key: 'version', label: 'search.columns.version' },
  ];

  function sortBy(key: ReleaseSortKey) {
    if (sortKey === key) {
      descending = !descending;
    } else {
      sortKey = key;
      descending = key === 'seeders' || key === 'size' || key === 'relevance';
    }
  }

  /** Number of the last search: the answer of an older one is left. */
  let lastSearch = 0;

  async function search() {
    const id = ++lastSearch;
    searching = true;
    error = null;
    try {
      const response = await searchApi.search(gameId, dlc?.appid);
      if (id !== lastSearch) return;
      releases = response.releases;
      outcomes = response.indexers;
      query = response.query;
      onsearched?.();
    } catch (err) {
      if (id !== lastSearch) return;
      const apiError = toApiError(err);
      error = { code: apiError.code, message: apiError.message };
    } finally {
      if (id === lastSearch) searching = false;
    }
  }

  async function loadPrevious() {
    try {
      releases = await searchApi.previous(gameId);
    } catch {
      releases = [];
    }
  }

  $effect(() => {
    // the results of the previous search are not those of the DLC
    if (dlc) {
      untrack(() => {
        releases = [];
        outcomes = [];
        query = null;
        void search();
      });
    }
  });

  /** Back to the releases of the game. */
  function leaveDlc() {
    lastSearch += 1;
    searching = false;
    dlc = null;
    outcomes = [];
    query = null;
    error = null;
    void loadPrevious();
  }

  onMount(loadPrevious);
</script>

<section class="card overflow-hidden">
  <div class="flex flex-wrap items-center justify-between gap-3 border-b border-line px-5 py-4">
    <div>
      <h2 class="text-base font-semibold">{t('search.title')}</h2>
      {#if dlc}
        <button class="chip mt-1.5 hover:text-fg" title={t('dlc.leave')} onclick={leaveDlc}>{dlc.title} ×</button>
      {/if}
      {#if query}
        <p class="mt-0.5 text-xs text-muted">{t('search.query', { query })}</p>
      {/if}
    </div>
    <button class="btn btn-primary" onclick={search} disabled={searching}>
      {#if searching}<Spinner size={15} class="text-accent-fg" />{:else}<Icon name="search" size={16} />{/if}
      {releases.length > 0 || query ? t('search.again') : t('search.run')}
    </button>
  </div>

  {#if error}
    <div class="flex flex-wrap items-center gap-3 px-5 py-4 text-sm text-danger">
      <Icon name="alert" size={16} />
      <span>{error.message}</span>
      {#if error.code === 'search.no_indexers'}
        <a class="btn btn-sm" href={resolve('/indexers')}>{t('nav.indexers')}</a>
      {/if}
    </div>
  {/if}

  {#if searching}
    <div class="flex items-center justify-center gap-3 py-12 text-sm text-muted">
      <Spinner size={18} />
      {t('search.searching')}
    </div>
  {:else}
    {#if outcomes.length > 0}
      <div class="flex flex-wrap gap-2 border-b border-line px-5 py-3">
        {#each outcomes as outcome (outcome.indexerId)}
          <span
            class={[
              'inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-xs',
              outcome.status === 'ok'
                ? 'bg-success/10 text-success'
                : outcome.status === 'paused'
                  ? 'bg-warning/10 text-warning'
                  : 'bg-danger/10 text-danger',
            ]}
            title={outcome.error ? translateError(outcome.errorCode, outcome.error, outcome.errorDetail) : undefined}
          >
            <Icon name={outcome.status === 'ok' ? 'check' : outcome.status === 'paused' ? 'pause' : 'alert'} size={12} />
            {outcome.name}
            {#if outcome.status === 'ok'}
              · {outcome.count}
            {:else if outcome.status === 'timeout'}
              · {t('search.timeout')}
            {:else if outcome.status === 'paused'}
              · {t('search.paused')}
            {:else}
              · {t('search.failed')}
            {/if}
          </span>
        {/each}
      </div>
    {/if}

    {#if releases.length === 0}
      {#if query}
        <p class="px-5 py-10 text-center text-sm text-muted">{t('search.noResults')}</p>
      {:else if !error}
        <p class="px-5 py-10 text-center text-sm text-muted">{t('search.hint')}</p>
      {/if}
    {:else}
      <div class="flex items-center justify-between px-5 py-2.5 text-xs text-muted">
        <span>{t('search.count', { count: visible.length })}</span>
        <div class="flex flex-wrap items-center gap-4">
          {#if protectedCount > 0 || hideProtected}
            <label class="flex items-center gap-2">
              <input
                type="checkbox"
                checked={hideProtected}
                onchange={(event) => setHideProtected(event.currentTarget.checked)}
              />
              {t('search.hideProtected', { count: protectedCount })}
            </label>
          {/if}
          {#if unrelatedCount > 0}
            <label class="flex items-center gap-2">
              <input type="checkbox" bind:checked={showUnrelated} />
              {t('search.showUnrelated', { count: unrelatedCount })}
            </label>
          {/if}
        </div>
      </div>
      <div class="overflow-x-auto">
        <table class="w-full text-sm">
          <thead class="border-y border-line bg-elevated/50 text-left text-[11px] tracking-wide text-subtle uppercase">
            <tr>
              {#each columns as column (column.key)}
                <th class={['px-3 py-2 font-semibold whitespace-nowrap', column.class]}>
                  <SortButton
                    label={t(column.label)}
                    active={sortKey === column.key}
                    {descending}
                    onclick={() => sortBy(column.key)}
                  />
                </th>
              {/each}
              <th class="px-3 py-2 font-semibold">{t('search.columns.languages')}</th>
              <th class="px-3 py-2 font-semibold">
                <SortButton
                  label={t('search.columns.risks')}
                  active={sortKey === 'risk'}
                  {descending}
                  onclick={() => sortBy('risk')}
                />
              </th>
              {#if actions}<th class="px-3 py-2"></th>{/if}
            </tr>
          </thead>
          <tbody class="divide-y divide-line">
            {#each visible as release (release.id)}
              <tr class={['hover:bg-hover/60', unrelated(release) && 'opacity-55']}>
                <td class="max-w-[28rem] px-3 py-2">
                  <div class="truncate font-medium" title={release.title}>{release.title}</div>
                  <div class="mt-1 flex flex-wrap gap-1">
                    {#if release.releaseType && !mayBeDlc(release)}
                      <span
                        class={[
                          'chip',
                          isPartialRelease(release) && 'border-warning/40 text-warning',
                        ]}
                      >
                        {t(`releaseType.${release.releaseType}`)}
                      </span>
                    {/if}
                    {#if release.protection}
                      <ProtectionChip protection={release.protection} />
                    {/if}
                    {#if release.releaseGroup}<span class="chip">{release.releaseGroup}</span>{/if}
                    {#if release.parsed?.dlcIncluded}<span class="chip">{t('search.dlcIncluded')}</span>{/if}
                    {#if mayBeDlc(release)}
                      <span class="chip border-warning/40 text-warning" title={t('dlc.unsureHelp')}>
                        {t('dlc.unsure')}
                      </span>
                    {:else if release.parsed?.dlc?.content === 'with_game'}
                      <span class="chip" title={release.parsed.dlc.title}>{t('dlc.withGame')}</span>
                    {/if}
                    {#if release.parsed?.build}<span class="chip">Build {release.parsed.build}</span>{/if}
                  </div>
                </td>
                <td class="px-3 py-2 whitespace-nowrap text-muted">{release.indexerName ?? '—'}</td>
                <td class="px-3 py-2 text-right whitespace-nowrap tabular-nums">{formatBytes(release.size, getLocale())}</td>
                <td
                  class={[
                    'px-3 py-2 text-right tabular-nums',
                    release.seeders === 0 ? 'text-danger' : release.seeders !== null && release.seeders >= 10 ? 'text-success' : '',
                  ]}
                >
                  {release.seeders ?? '—'}
                </td>
                <td class="px-3 py-2 text-right whitespace-nowrap text-muted tabular-nums">{formatAge(release.publishedAt)}</td>
                <td class="px-3 py-2 whitespace-nowrap">{releaseVersion(release) ?? '—'}</td>
                <td class="px-3 py-2">
                  {#if release.languages.length > 0}
                    <div class="flex flex-wrap gap-1">
                      {#each release.languages as language (language)}
                        <span class="rounded bg-elevated px-1.5 py-0.5 text-[11px] font-semibold">{language}</span>
                      {/each}
                    </div>
                  {:else}
                    <span class="text-subtle">—</span>
                  {/if}
                </td>
                <td class="px-3 py-2"><RiskBadges flags={release.riskFlags} /></td>
                {#if actions}
                  <td class="px-3 py-2 text-right">{@render actions(release)}</td>
                {/if}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {/if}
</section>
