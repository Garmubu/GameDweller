<script lang="ts">
  import { installApi, type InstallationView } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { formatDateTime, formatPlaytime } from '$lib/utils/format';

  import ExecutableDialog from './ExecutableDialog.svelte';

  interface Props {
    installation: InstallationView;
    running: boolean;
    onchanged: () => void;
    /** The executable chooser is open. */
    choosing?: boolean;
  }

  let { installation, running, onchanged, choosing = $bindable(false) }: Props = $props();

  let confirmForget = $state(false);
  let forgetting = $state(false);

  const steps = $derived(
    (installation.installerKind ?? '')
      .split('+')
      .filter((step) => step !== '')
      .map((step) => t(`installerKind.${step}`)),
  );

  async function openFolder() {
    try {
      await installApi.openFolder(installation.gameId);
    } catch (err) {
      notify('error', errorMessage(err));
    }
  }

  async function forget() {
    forgetting = true;
    try {
      await installApi.forget(installation.gameId);
      notify('success', t('install.forgotten'));
      onchanged();
    } catch (err) {
      notify('error', errorMessage(err));
    } finally {
      forgetting = false;
      confirmForget = false;
    }
  }
</script>

<div class="card p-4">
  <dl class="grid grid-cols-[10rem_1fr] gap-x-4 gap-y-2.5 text-sm">
    <dt class="text-muted">{t('install.folder')}</dt>
    <dd class="flex min-w-0 items-center gap-2">
      <span class="truncate font-mono text-xs" title={installation.path}>{installation.path}</span>
      {#if installation.folderExists}
        <button class="btn btn-sm btn-ghost shrink-0" onclick={openFolder}>
          <Icon name="folder" size={14} />
          {t('install.openFolder')}
        </button>
      {:else}
        <span class="chip text-danger">{t('install.folderMissing')}</span>
      {/if}
    </dd>

    <dt class="text-muted">{t('install.executable')}</dt>
    <dd class="flex min-w-0 items-center gap-2">
      {#if installation.executable}
        <span
          class={['truncate font-mono text-xs', !installation.executableExists && 'text-danger']}
          title={installation.executablePath ?? ''}
        >
          {installation.executable}
        </span>
      {:else}
        <span class="text-warning">{t('install.noExecutable')}</span>
      {/if}
      <button class="btn btn-sm btn-ghost shrink-0" onclick={() => (choosing = true)}>
        <Icon name="terminal" size={14} />
        {t('common.edit')}
      </button>
    </dd>

    {#if installation.arguments}
      <dt class="text-muted">{t('install.arguments')}</dt>
      <dd class="font-mono text-xs">{installation.arguments}</dd>
    {/if}

    <dt class="text-muted">{t('install.playtime')}</dt>
    <dd>
      {installation.playtimeSeconds > 0 ? formatPlaytime(installation.playtimeSeconds) : t('install.neverPlayed')}
      {#if installation.lastPlayedAt}
        <span class="text-muted">
          · {t('install.lastPlayed', { date: formatDateTime(installation.lastPlayedAt, getLocale()) })}
        </span>
      {/if}
      {#if running}
        <span class="chip ml-2 text-success">{t('install.running')}</span>
      {/if}
    </dd>

    <dt class="text-muted">{t('install.installedOn')}</dt>
    <dd>
      {formatDateTime(installation.installedAt, getLocale())}
      {#if steps.length > 0}
        <span class="text-muted">· {steps.join(' → ')}</span>
      {/if}
    </dd>
  </dl>

  <div class="mt-4 flex justify-end">
    <button class="btn btn-sm btn-ghost text-muted" onclick={() => (confirmForget = true)} disabled={running}>
      {t('install.forget')}
    </button>
  </div>
</div>

<ExecutableDialog open={choosing} {installation} onclose={() => (choosing = false)} onsaved={onchanged} />

<ConfirmDialog
  open={confirmForget}
  title={t('install.forgetTitle')}
  message={t('install.forgetMessage', { path: installation.path })}
  confirmLabel={t('install.forget')}
  busy={forgetting}
  onconfirm={forget}
  oncancel={() => (confirmForget = false)}
/>
