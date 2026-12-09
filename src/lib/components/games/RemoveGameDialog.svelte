<script lang="ts">
  import { libraryApi, type RemovalOutcome, type RemovalPreview } from '$lib/api';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { formatBytes } from '$lib/utils/format';

  interface Props {
    open: boolean;
    gameId: number;
    title: string;
    onclose: () => void;
    /** The game left the library. */
    onremoved: () => void;
    /** The removal is incomplete: the game stays with what is left. */
    onincomplete: () => void;
  }

  let { open, gameId, title, onclose, onremoved, onincomplete }: Props = $props();

  let preview = $state<RemovalPreview | null>(null);
  let loadError = $state<string | null>(null);
  let outsideConfirmed = $state(false);
  let running = $state(false);

  $effect(() => {
    if (open) {
      preview = null;
      loadError = null;
      outsideConfirmed = false;
      void load(gameId);
    }
  });

  async function load(id: number) {
    try {
      preview = await libraryApi.removePreview(id);
    } catch (err) {
      loadError = errorMessage(err);
    }
  }

  const downloadsSize = $derived(preview?.downloads.reduce((total, files) => total + files.size, 0) ?? 0);
  const outside = $derived(preview?.installation && !preview.installation.inGamesFolder ? preview.installation : null);
  const blocked = $derived(!preview || running || (outside !== null && !outsideConfirmed));

  function report(outcome: RemovalOutcome) {
    for (const torrent of outcome.torrentsInClient) {
      notify('warning', t('removal.torrentInClient', { name: torrent }));
    }
  }

  async function remove() {
    running = true;
    try {
      const outcome = await libraryApi.remove(gameId, outside?.path ?? null);
      report(outcome);
      if (outcome.removed) {
        notify('success', t('removal.done', { title, size: formatBytes(outcome.freed, getLocale()) }));
        onremoved();
      } else {
        notify('error', t('removal.incomplete', { title }));
        onincomplete();
      }
      onclose();
    } catch (err) {
      notifyError(err);
    } finally {
      running = false;
    }
  }
</script>

<Modal {open} title={t('removal.title', { title })} size="max-w-xl" onclose={() => !running && onclose()}>
  <div class="space-y-3 p-5 text-sm">
    {#if loadError}
      <p class="rounded-lg bg-danger/10 px-3 py-2 text-danger">{loadError}</p>
    {:else if !preview}
      <div class="flex justify-center py-6"><Spinner size={20} /></div>
    {:else}
      <p>{t('removal.intro')}</p>
      <ul class="space-y-2">
        {#if preview.installation}
          <li class="rounded-lg bg-elevated px-3 py-2">
            <div class="flex items-baseline justify-between gap-3">
              <span>{t('removal.installed')}</span>
              <span class="shrink-0 text-muted">{formatBytes(preview.installation.size, getLocale())}</span>
            </div>
            <p class="truncate font-mono text-xs text-muted" title={preview.installation.path}>
              {preview.installation.path}
            </p>
          </li>
        {/if}
        {#if preview.downloads.length > 0}
          <li class="rounded-lg bg-elevated px-3 py-2">
            <div class="flex items-baseline justify-between gap-3">
              <span>{t('removal.downloads', { count: preview.downloads.length })}</span>
              <span class="shrink-0 text-muted">{formatBytes(downloadsSize, getLocale())}</span>
            </div>
            {#each preview.downloads as files (files.name)}
              <p class="truncate font-mono text-xs text-muted" title={files.path ?? files.name}>{files.name}</p>
            {/each}
          </li>
        {/if}
        <li class="rounded-lg bg-elevated px-3 py-2">{t('removal.history')}</li>
      </ul>
      <p class="text-muted">{t('uninstall.saves')}</p>
      {#if outside}
        <div class="space-y-2 rounded-lg bg-warning/10 px-3 py-2 text-warning">
          <p>{t('uninstall.outside')}</p>
          <label class="flex items-start gap-2">
            <input type="checkbox" class="mt-0.5" bind:checked={outsideConfirmed} disabled={running} />
            <span class="break-all">{t('uninstall.confirmOutside', { path: outside.path })}</span>
          </label>
        </div>
      {/if}
      <p class="text-danger">{t('removal.final')}</p>
      {#if running}
        <p class="flex items-center gap-2 text-muted"><Spinner size={14} />{t('removal.running')}</p>
      {/if}
    {/if}
  </div>
  {#snippet footer()}
    <button class="btn" onclick={onclose} disabled={running}>{t('common.cancel')}</button>
    <button class="btn btn-danger" onclick={remove} disabled={blocked}>
      {#if running}<Spinner size={14} class="text-white" />{/if}
      {t('removal.action')}
    </button>
  {/snippet}
</Modal>
