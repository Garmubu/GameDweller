<script lang="ts">
  import { prowlarrApi, type SyncReport } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { errorMessage } from '$lib/utils/errors';

  interface Props {
    open: boolean;
    onclose: () => void;
    onsynced: (report: SyncReport) => void;
  }

  let { open, onclose, onsynced }: Props = $props();

  let url = $state('http://localhost:9696');
  let apiKey = $state('');
  let hasStoredKey = $state(false);
  let busy = $state<'test' | 'sync' | null>(null);
  let message = $state<{ ok: boolean; text: string } | null>(null);

  $effect(() => {
    if (!open) return;
    message = null;
    apiKey = '';
    prowlarrApi
      .status()
      .then((status) => {
        if (status.url) url = status.url;
        hasStoredKey = status.hasApiKey;
      })
      .catch(() => {
        hasStoredKey = false;
      });
  });

  async function test() {
    busy = 'test';
    message = null;
    try {
      const version = await prowlarrApi.test(url, apiKey.trim() || null);
      message = { ok: true, text: t('prowlarr.testOk', { version }) };
    } catch (err) {
      message = { ok: false, text: errorMessage(err) };
    } finally {
      busy = null;
    }
  }

  async function sync() {
    busy = 'sync';
    message = null;
    try {
      const report = await prowlarrApi.sync(url, apiKey.trim() || null);
      hasStoredKey = true;
      apiKey = '';
      message = {
        ok: true,
        text: t('prowlarr.synced', { added: report.added, updated: report.updated, removed: report.removed }),
      };
      onsynced(report);
    } catch (err) {
      message = { ok: false, text: errorMessage(err) };
    } finally {
      busy = null;
    }
  }
</script>

<Modal {open} {onclose} title={t('prowlarr.title')} size="max-w-lg">
  <div class="space-y-4 px-5 py-4">
    <p class="text-sm text-muted">{t('prowlarr.description')}</p>
    <div>
      <label class="label" for="prowlarr-url">{t('prowlarr.url')}</label>
      <input id="prowlarr-url" class="input font-mono" bind:value={url} />
    </div>
    <div>
      <label class="label" for="prowlarr-key">{t('prowlarr.apiKey')}</label>
      <input
        id="prowlarr-key"
        class="input font-mono"
        type="password"
        bind:value={apiKey}
        autocomplete="off"
        placeholder={hasStoredKey ? t('indexers.fields.apiKeyStored') : ''}
      />
      <p class="mt-1 text-xs text-subtle">{t('prowlarr.apiKeyHelp')}</p>
    </div>
    {#if message}
      <p class={['flex items-center gap-2 text-sm', message.ok ? 'text-success' : 'text-danger']}>
        <Icon name={message.ok ? 'check' : 'alert'} size={15} />
        {message.text}
      </p>
    {/if}
  </div>
  {#snippet footer()}
    <button class="btn mr-auto" onclick={test} disabled={busy !== null}>
      {#if busy === 'test'}<Spinner size={14} />{:else}<Icon name="flask" size={15} />{/if}
      {t('common.test')}
    </button>
    <button class="btn" onclick={onclose}>{t('common.close')}</button>
    <button class="btn btn-primary" onclick={sync} disabled={busy !== null || (!hasStoredKey && apiKey.trim() === '')}>
      {#if busy === 'sync'}<Spinner size={14} class="text-accent-fg" />{:else}<Icon name="refresh" size={15} />{/if}
      {t('prowlarr.sync')}
    </button>
  {/snippet}
</Modal>
