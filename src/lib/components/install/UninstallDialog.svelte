<script lang="ts">
  import { installApi, type UninstallOutcome, type UninstallPreview } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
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
    /** The game was removed from the computer. */
    ondone: () => void;
  }

  let { open, gameId, title, onclose, ondone }: Props = $props();

  let preview = $state<UninstallPreview | null>(null);
  let loadError = $state<string | null>(null);
  let outsideConfirmed = $state(false);
  let running = $state(false);
  /** Files that could not be deleted. */
  let left = $state<UninstallOutcome | null>(null);

  $effect(() => {
    if (open) {
      preview = null;
      loadError = null;
      outsideConfirmed = false;
      left = null;
      void load(gameId);
    }
  });

  async function load(id: number) {
    try {
      preview = await installApi.uninstallPreview(id);
    } catch (err) {
      loadError = errorMessage(err);
    }
  }

  async function uninstall() {
    if (!preview) return;
    running = true;
    try {
      const outcome = await installApi.uninstall(gameId, preview.inGamesFolder ? null : preview.path);
      if (outcome.leftCount > 0) {
        left = outcome;
        return;
      }
      notify('success', t('uninstall.done', { title, size: formatBytes(outcome.freed, getLocale()) }));
      ondone();
      onclose();
    } catch (err) {
      notifyError(err);
    } finally {
      running = false;
    }
  }

  async function openFolder() {
    try {
      await installApi.openFolder(gameId);
    } catch (err) {
      notifyError(err);
    }
  }

  const blocked = $derived(!preview || running || (!preview.inGamesFolder && !outsideConfirmed));
</script>

<Modal {open} title={t('uninstall.title', { title })} size="max-w-xl" onclose={() => !running && onclose()}>
  <div class="space-y-3 p-5 text-sm">
    {#if loadError}
      <p class="rounded-lg bg-danger/10 px-3 py-2 text-danger">{loadError}</p>
    {:else if !preview}
      <div class="flex justify-center py-6"><Spinner size={20} /></div>
    {:else if left}
      <p class="rounded-lg bg-danger/10 px-3 py-2 text-danger">
        {t('uninstall.left', { count: left.leftCount })}
      </p>
      <ul class="max-h-48 space-y-0.5 overflow-y-auto font-mono text-xs text-muted">
        {#each left.left as file (file)}
          <li class="truncate" title={file}>{file}</li>
        {/each}
      </ul>
      {#if left.leftCount > left.left.length}
        <p class="text-xs text-muted">{t('uninstall.more', { count: left.leftCount - left.left.length })}</p>
      {/if}
      <button class="btn btn-sm" onclick={openFolder}>
        <Icon name="folder" size={14} />
        {t('install.openFolder')}
      </button>
    {:else}
      <p>{t('uninstall.folder', { size: formatBytes(preview.size, getLocale()) })}</p>
      <p class="truncate rounded-lg bg-elevated px-3 py-2 font-mono text-xs" title={preview.path}>{preview.path}</p>
      {#if preview.uninstaller}
        <p class="text-muted">
          {t('uninstall.uninstaller', { installer: t(`installerKind.${preview.uninstaller}`) })}
        </p>
      {/if}
      <p class="text-muted">{preview.downloadKept ? t('uninstall.downloadKept') : t('uninstall.noDownload')}</p>
      <p class="text-muted">{t('uninstall.saves')}</p>
      {#if !preview.inGamesFolder}
        <div class="space-y-2 rounded-lg bg-warning/10 px-3 py-2 text-warning">
          <p>{t('uninstall.outside')}</p>
          <label class="flex items-start gap-2">
            <input type="checkbox" class="mt-0.5" bind:checked={outsideConfirmed} disabled={running} />
            <span class="break-all">{t('uninstall.confirmOutside', { path: preview.path })}</span>
          </label>
        </div>
      {/if}
      {#if running}
        <p class="flex items-center gap-2 text-muted"><Spinner size={14} />{t('uninstall.running')}</p>
      {/if}
    {/if}
  </div>
  {#snippet footer()}
    {#if left}
      <button class="btn" onclick={onclose}>{t('common.close')}</button>
      <button class="btn btn-danger" onclick={uninstall} disabled={running}>
        {#if running}<Spinner size={14} class="text-white" />{/if}
        {t('uninstall.retry')}
      </button>
    {:else}
      <button class="btn" onclick={onclose} disabled={running}>{t('common.cancel')}</button>
      <button class="btn btn-danger" onclick={uninstall} disabled={blocked}>
        {#if running}<Spinner size={14} class="text-white" />{/if}
        {t('uninstall.action')}
      </button>
    {/if}
  {/snippet}
</Modal>
