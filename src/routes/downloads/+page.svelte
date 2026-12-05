<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';

  import { resolve } from '$app/paths';
  import { ACTIVE_DOWNLOAD_STATES, type Download, downloadsApi } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import DownloadItem from '$lib/components/DownloadItem.svelte';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  let downloads = $state<Download[] | null>(null);
  let error = $state<string | null>(null);
  let toRemove = $state<Download | null>(null);
  let removeFromClient = $state(true);
  let deleteFiles = $state(false);
  let removing = $state(false);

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

  async function remove() {
    if (!toRemove) return;
    removing = true;
    try {
      await downloadsApi.remove(toRemove.id, removeFromClient, removeFromClient && deleteFiles);
      toRemove = null;
      await load();
    } catch (err) {
      notify('error', errorMessage(err));
    } finally {
      removing = false;
    }
  }

  onMount(() => {
    void load();
    const unlisten = listen<Download[] | null>('downloads-changed', (event) => {
      if (Array.isArray(event.payload)) {
        downloads = event.payload;
      } else {
        void load();
      }
    });
    return () => {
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
    {#snippet item(download: Download)}
      <DownloadItem {download}>
        {#snippet actions()}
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
    <label class="flex items-center gap-2">
      <input type="checkbox" bind:checked={removeFromClient} />
      {t('downloads.removeFromClient')}
    </label>
    {#if removeFromClient}
      <label class="flex items-center gap-2 text-danger">
        <input type="checkbox" bind:checked={deleteFiles} />
        {t('downloads.deleteFiles')}
      </label>
    {/if}
  </div>
</ConfirmDialog>
