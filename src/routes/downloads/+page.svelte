<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import { resolve } from '$app/paths';
  import {
    ACTIVE_DOWNLOAD_STATES,
    type BuiltinAction,
    type BuiltinTorrent,
    type Download,
    downloadsApi,
  } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import DownloadItem from '$lib/components/DownloadItem.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';
  import { builtinActions } from '$lib/utils/downloads';
  import { errorMessage } from '$lib/utils/errors';
  import { formatBytes } from '$lib/utils/format';

  let downloads = $state<Download[] | null>(null);
  let error = $state<string | null>(null);
  let toRemove = $state<Download | null>(null);
  let removeFromClient = $state(true);
  let deleteFiles = $state(false);
  let removing = $state(false);
  /** Torrents of the integrated client, by info hash. */
  let torrents = $state<Record<string, BuiltinTorrent>>({});
  let shared = $state<Download | null>(null);
  let deletingShared = $state(false);
  const torrentOf = (download: Download) => (download.integrated ? torrents[download.clientHash ?? ''] : undefined);

  const active = $derived((downloads ?? []).filter((d) => ACTIVE_DOWNLOAD_STATES.includes(d.state)));
  const finished = $derived((downloads ?? []).filter((d) => !ACTIVE_DOWNLOAD_STATES.includes(d.state)));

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
      const list = await downloadsApi.builtin();
      torrents = Object.fromEntries(list.map((torrent) => [torrent.infoHash, torrent]));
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
      await downloadsApi.deleteSharedFiles(shared.id);
      shared = null;
      await refresh();
    } catch (err) {
      notifyError(err);
    } finally {
      deletingShared = false;
    }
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
    const unlisten = listen<Download[] | null>('downloads-changed', (event) => {
      if (Array.isArray(event.payload)) {
        downloads = event.payload;
      } else {
        void load();
      }
    });
    return () => {
      clearInterval(timer);
      void unlisten.then((stop) => stop());
    };
  });
</script>

<div class="mx-auto max-w-5xl px-8 py-7">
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
    {#snippet button(action: BuiltinAction, icon: 'pause' | 'play' | 'downloads' | 'refresh' | 'stop', torrent: BuiltinTorrent)}
      <button
        class="btn btn-ghost btn-sm text-subtle hover:text-fg"
        onclick={() => act(torrent, action)}
        aria-label={t(`downloads.action.${action}`)}
        title={t(`downloads.action.${action}`)}
      >
        <Icon name={icon} size={14} />
      </button>
    {/snippet}

    {#snippet item(download: Download)}
      {@const torrent = torrentOf(download)}
      <DownloadItem {download} {torrent}>
        {#snippet actions()}
          {#if torrent}
            {@const can = builtinActions(torrent)}
            {#if can.pause}{@render button('pause', 'pause', torrent)}{/if}
            {#if can.resume}{@render button('resume', 'play', torrent)}{/if}
            {#if can.downloadNow}{@render button('downloadNow', 'downloads', torrent)}{/if}
            {#if can.share}{@render button('share', 'refresh', torrent)}{/if}
            {#if can.stopSharing}{@render button('stopSharing', 'stop', torrent)}{/if}
            {#if download.installed && torrent.finishedAt}
              <button class="btn btn-ghost btn-sm" onclick={() => (shared = download)}>
                {t('downloads.deleteShared')}
              </button>
            {/if}
          {/if}
          <button
            class="btn btn-ghost btn-sm text-subtle hover:text-danger"
            onclick={() => {
              toRemove = download;
              removeFromClient = true;
              deleteFiles = false;
            }}
            aria-label={t('downloads.remove')}
            title={t('downloads.remove')}
          >
            <Icon name="trash" size={14} />
          </button>
        {/snippet}
      </DownloadItem>
    {/snippet}

    {#if active.length > 0}
      <h2 class="label mb-3">{t('downloads.active', { count: active.length })}</h2>
      <div class="mb-8 space-y-3">
        {#each active as download (download.id)}
          {@render item(download)}
        {/each}
      </div>
    {/if}
    {#if finished.length > 0}
      <h2 class="label mb-3">{t('downloads.finished')}</h2>
      <div class="space-y-3">
        {#each finished as download (download.id)}
          {@render item(download)}
        {/each}
      </div>
    {/if}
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
    title: shared?.releaseTitle ?? '',
    size: formatBytes((shared && torrentOf(shared)?.size) || (shared?.totalSize ?? 0), getLocale()),
  })}
  confirmLabel={t('downloads.deleteShared')}
  danger
  busy={deletingShared}
  onconfirm={deleteShared}
  oncancel={() => (shared = null)}
>
  {#if shared && torrentOf(shared)?.private}
    <p class="text-sm text-warning">{t('downloads.privateReminder')}</p>
  {/if}
</ConfirmDialog>
