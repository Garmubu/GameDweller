<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import { resolve } from '$app/paths';
  import {
    type ActivityEvent,
    activityApi,
    type ActivityKind,
    type Game,
    libraryApi,
    securityApi,
    type SecurityReport,
  } from '$lib/api';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import SecurityReportCard from '$lib/components/security/SecurityReportCard.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import { getLocale, t, tOr } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { ACTIVITY_GROUPS, describeActivity, reportOf } from '$lib/utils/activity';
  import { errorMessage } from '$lib/utils/errors';
  import { formatDateTime } from '$lib/utils/format';

  const PAGE_SIZE = 100;

  let events = $state<ActivityEvent[]>([]);
  let games = $state<Game[]>([]);
  let groups = $state<string[]>([]);
  let gameId = $state<number | null>(null);
  let loading = $state(true);
  let loadingMore = $state(false);
  let complete = $state(false);
  let loadError = $state<string | null>(null);
  let report = $state<SecurityReport | null>(null);
  let openingReport = $state<number | null>(null);

  const kinds = $derived(
    ACTIVITY_GROUPS.filter((group) => groups.includes(group.id)).flatMap((group) => group.kinds) as ActivityKind[],
  );

  async function load() {
    loading = true;
    loadError = null;
    try {
      const page = await activityApi.list({ kinds, gameId, limit: PAGE_SIZE });
      events = page;
      complete = page.length < PAGE_SIZE;
    } catch (err) {
      loadError = errorMessage(err);
    } finally {
      loading = false;
    }
  }

  async function loadMore() {
    if (loadingMore || complete || loading || events.length === 0) return;
    loadingMore = true;
    try {
      const last = events[events.length - 1];
      const page = await activityApi.list({ kinds, gameId, beforeId: last?.id ?? null, limit: PAGE_SIZE });
      events = [...events, ...page];
      complete = page.length < PAGE_SIZE;
    } catch (err) {
      notify('error', errorMessage(err));
    } finally {
      loadingMore = false;
    }
  }

  /** New events appear without losing the loaded history. */
  async function refreshHead() {
    if (loading) return;
    try {
      const page = await activityApi.list({ kinds, gameId, limit: 50 });
      const known = new Set(events.map((event) => event.id));
      const fresh = page.filter((event) => !known.has(event.id));
      if (fresh.length > 0) events = [...fresh, ...events];
    } catch {
      // The next refresh will try again.
    }
  }

  function toggleGroup(id: string) {
    groups = groups.includes(id) ? groups.filter((group) => group !== id) : [...groups, id];
  }

  async function openReport(id: number) {
    openingReport = id;
    try {
      report = await securityApi.get(id);
    } catch (err) {
      notify('error', errorMessage(err));
    } finally {
      openingReport = null;
    }
  }

  $effect(() => {
    // Reload when the filters change.
    void kinds;
    void gameId;
    void load();
  });

  onMount(() => {
    void libraryApi
      .list({ sort: 'title', descending: false, status: null, genre: null, search: null })
      .then((list) => (games = list))
      .catch(() => {});
    const refresh = () => void refreshHead();
    const subscriptions = [
      'library-changed',
      'downloads-changed',
      'security-changed',
      'tests-changed',
      'install-finished',
    ].map((name) => listen(name, refresh));
    const timer = setInterval(refresh, 15_000);
    return () => {
      clearInterval(timer);
      for (const subscription of subscriptions) {
        void subscription.then((stop) => stop());
      }
    };
  });

  const levelStyle: Record<string, { icon: 'check' | 'alert' | 'info'; color: string }> = {
    success: { icon: 'check', color: 'text-success' },
    warning: { icon: 'alert', color: 'text-warning' },
    error: { icon: 'alert', color: 'text-danger' },
    info: { icon: 'info', color: 'text-info' },
  };
</script>

<div class="mx-auto flex h-full max-w-6xl flex-col px-8 py-7">
  <PageHeader title={t('nav.activity')} subtitle={t('activity.subtitle')}>
    {#snippet actions()}
      <button class="btn btn-sm" onclick={load} disabled={loading}>
        {#if loading}<Spinner size={14} />{:else}<Icon name="refresh" size={15} />{/if}
        {t('activity.refresh')}
      </button>
    {/snippet}
  </PageHeader>

  <div class="mb-4 flex flex-wrap items-center gap-2">
    {#each ACTIVITY_GROUPS as group (group.id)}
      <button
        class={[
          'rounded-full border px-3 py-1 text-xs transition-colors',
          groups.includes(group.id) ? 'border-accent bg-accent/15 text-accent-strong' : 'border-line text-muted hover:bg-hover',
        ]}
        aria-pressed={groups.includes(group.id)}
        onclick={() => toggleGroup(group.id)}
      >
        {t(`activity.groups.${group.id}`)}
      </button>
    {/each}
    <select
      class="input ml-auto w-56"
      aria-label={t('activity.game')}
      value={gameId === null ? '' : String(gameId)}
      onchange={(event) => (gameId = event.currentTarget.value === '' ? null : Number(event.currentTarget.value))}
    >
      <option value="">{t('activity.allGames')}</option>
      {#each games as game (game.id)}
        <option value={String(game.id)}>{game.title}</option>
      {/each}
    </select>
  </div>

  {#if loadError}
    <EmptyState icon="alert" title={t('errors.generic')} description={loadError}>
      <button class="btn" onclick={load}>{t('common.retry')}</button>
    </EmptyState>
  {:else if loading && events.length === 0}
    <div class="flex justify-center py-16"><Spinner size={24} /></div>
  {:else if events.length === 0}
    <EmptyState
      icon="activity"
      title={t('activity.emptyTitle')}
      description={groups.length > 0 || gameId !== null ? t('activity.emptyFiltered') : t('activity.empty')}
    />
  {:else}
    <div class="card min-h-0 flex-1 overflow-hidden">
      <VirtualList
        items={events}
        itemHeight={68}
        key={(event) => event.id}
        onend={loadMore}
        class="h-full"
      >
        {#snippet row(event: ActivityEvent)}
          {@const style = levelStyle[event.level] ?? levelStyle.info}
          {@const reportId = reportOf(event)}
          <div class="flex h-full items-center gap-3 border-b border-line px-4">
            <Icon name={style?.icon ?? 'info'} size={16} class={['shrink-0', style?.color ?? ''].join(' ')} />
            <div class="min-w-0 flex-1">
              <p class="truncate text-sm" title={event.message}>{describeActivity(event, t, tOr)}</p>
              <p class="mt-0.5 flex items-center gap-2 text-xs text-subtle">
                <span>{formatDateTime(event.timestamp, getLocale())}</span>
                <span class="chip">{t(`activity.kind.${event.kind}`)}</span>
                {#if event.gameId !== null && event.gameTitle}
                  <a class="truncate hover:text-fg hover:underline" href={resolve('/library/[id]', { id: String(event.gameId) })}>
                    {event.gameTitle}
                  </a>
                {/if}
              </p>
            </div>
            {#if reportId !== null}
              <button class="btn btn-sm shrink-0" onclick={() => openReport(reportId)} disabled={openingReport === reportId}>
                {#if openingReport === reportId}<Spinner size={13} />{:else}<Icon name="shield" size={14} />{/if}
                {t('activity.openReport')}
              </button>
            {/if}
          </div>
        {/snippet}
      </VirtualList>
    </div>
    {#if loadingMore}
      <div class="flex justify-center py-2"><Spinner size={16} /></div>
    {/if}
  {/if}
</div>

<Modal open={report !== null} title={t('activity.report')} size="max-w-4xl" onclose={() => (report = null)}>
  {#if report}
    <SecurityReportCard {report} />
  {/if}
</Modal>
