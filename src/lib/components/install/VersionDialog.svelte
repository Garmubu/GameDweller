<script lang="ts">
  import { installApi, type InstallationView } from '$lib/api';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { versionLabel } from '$lib/utils/releases';

  interface Props {
    open: boolean;
    installation: InstallationView;
    onclose: () => void;
    onsaved: () => void;
  }

  let { open, installation, onclose, onsaved }: Props = $props();

  let version = $state('');
  let saving = $state(false);
  let error = $state<string | null>(null);

  $effect(() => {
    if (open) {
      version = versionLabel(installation) ?? '';
      error = null;
    }
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    saving = true;
    error = null;
    try {
      await installApi.setVersion(installation.gameId, version);
      onsaved();
      onclose();
    } catch (err) {
      error = errorMessage(err);
    } finally {
      saving = false;
    }
  }
</script>

<Modal {open} title={t('install.versionTitle')} size="max-w-md" {onclose}>
  <form id="version-form" class="space-y-2 p-5 text-sm" onsubmit={save}>
    <label class="label" for="installed-version">{t('install.version')}</label>
    <input id="installed-version" class="input" bind:value={version} placeholder="1.2.3" autocomplete="off" />
    <p class="text-xs text-muted">{t('install.versionHelp')}</p>
    {#if error}<p class="text-danger">{error}</p>{/if}
  </form>

  {#snippet footer()}
    <button class="btn btn-ghost" onclick={onclose}>{t('common.cancel')}</button>
    <button class="btn btn-primary" form="version-form" type="submit" disabled={saving}>
      {#if saving}<Spinner size={14} />{/if}
      {t('common.save')}
    </button>
  {/snippet}
</Modal>
