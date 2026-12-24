<script lang="ts">
  import { installApi, type InstallationView } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { formatBytes, formatDateTime, formatPlaytime } from '$lib/utils/format';

  import { versionLabel } from '$lib/utils/releases';

  import ExecutableDialog from './ExecutableDialog.svelte';
  import VersionDialog from './VersionDialog.svelte';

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
  let menuOpen = $state(false);
  let editingVersion = $state(false);
  let confirmRollBack = $state(false);
  let rollingBack = $state(false);

  async function rollBack() {
    rollingBack = true;
    try {
      await installApi.rollBack(installation.gameId);
      onchanged();
    } catch (err) {
      notifyError(err);
    } finally {
      rollingBack = false;
      confirmRollBack = false;
    }
  }
  let menu = $state<HTMLDivElement | null>(null);

  /** Closes the menu on a click outside it or on Escape. */
  function closeMenu(event: MouseEvent | KeyboardEvent) {
    if (!menuOpen) return;
    if (event instanceof KeyboardEvent ? event.key === 'Escape' : !menu?.contains(event.target as Node)) {
      menuOpen = false;
    }
  }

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
      notifyError(err);
    }
  }

  async function forget() {
    forgetting = true;
    try {
      await installApi.forget(installation.gameId);
      notify('success', t('install.forgotten'));
      onchanged();
    } catch (err) {
      notifyError(err);
    } finally {
      forgetting = false;
      confirmForget = false;
    }
  }
</script>

<div class="card p-4">
  <dl class="grid grid-cols-[10rem_1fr] gap-x-4 gap-y-2.5 text-sm">
    <dt class="text-muted">{t('install.version')}</dt>
    <dd class="flex min-w-0 items-center gap-2">
      <span class={installation.versionSource ? 'font-medium' : 'text-muted'}>
        {versionLabel(installation) ?? t('install.versionUnknown')}
      </span>
      {#if installation.versionSource}
        <span class="text-xs text-muted">{t(`install.versionSource.${installation.versionSource}`)}</span>
      {/if}
      <button class="btn btn-sm btn-ghost shrink-0" onclick={() => (editingVersion = true)}>
        <Icon name="edit" size={14} />
        {t('common.edit')}
      </button>
    </dd>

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

    {#if installation.backup}
      <dt class="text-muted">{t('update.previous')}</dt>
      <dd class="flex min-w-0 flex-wrap items-center gap-2">
        <span>{versionLabel(installation.backup) ?? t('install.versionUnknown')}</span>
        <span class="text-xs text-muted">
          {t('update.keptUntil', {
            date: formatDateTime(installation.backup.expiresAt, getLocale()),
            size: formatBytes(installation.backup.size, getLocale()),
          })}
        </span>
        <button class="btn btn-sm btn-ghost shrink-0" onclick={() => (confirmRollBack = true)} disabled={running}>
          <Icon name="undo" size={14} />
          {t('update.rollBack')}
        </button>
      </dd>
    {/if}

    {#if installation.components.length > 1}
      <dt class="text-muted">{t('install.contents')}</dt>
      <dd class="space-y-1">
        {#each installation.components as component (component.id)}
          <div class="flex min-w-0 items-center gap-2">
            <span class="chip shrink-0">{t(`install.componentKind.${component.kind}`)}</span>
            <span class="truncate" title={component.title}>{component.title}</span>
            <span class="shrink-0 text-xs text-muted">{formatDateTime(component.installedAt, getLocale())}</span>
          </div>
        {/each}
      </dd>
    {/if}
  </dl>

  <div class="relative mt-4 flex justify-end" bind:this={menu}>
    <button
      class="btn btn-sm btn-ghost text-muted"
      aria-label={t('install.moreActions')}
      aria-haspopup="menu"
      aria-expanded={menuOpen}
      onclick={() => (menuOpen = !menuOpen)}
    >
      <Icon name="more" size={16} />
    </button>
    {#if menuOpen}
      <div
        class="absolute right-0 bottom-full z-10 mb-1 w-72 rounded-lg border border-line bg-elevated p-1 shadow-panel"
        role="menu"
      >
        <button
          class="w-full rounded-md px-3 py-2 text-left text-sm hover:bg-white/5 disabled:opacity-50"
          role="menuitem"
          disabled={running}
          onclick={() => {
            menuOpen = false;
            confirmForget = true;
          }}
        >
          {t('install.forget')}
          <span class="block text-xs text-muted">{t('install.forgetHint')}</span>
        </button>
      </div>
    {/if}
  </div>
</div>

<svelte:window onclick={closeMenu} onkeydown={closeMenu} />

<ExecutableDialog open={choosing} {installation} onclose={() => (choosing = false)} onsaved={onchanged} />

<VersionDialog
  open={editingVersion}
  {installation}
  onclose={() => (editingVersion = false)}
  onsaved={onchanged}
/>

<ConfirmDialog
  open={confirmRollBack}
  title={t('update.rollBackTitle')}
  message={t(installation.backup?.wholeFolder ? 'update.rollBackFolder' : 'update.rollBackFiles')}
  confirmLabel={t('update.rollBack')}
  busy={rollingBack}
  onconfirm={rollBack}
  oncancel={() => (confirmRollBack = false)}
/>

<ConfirmDialog
  open={confirmForget}
  title={t('install.forgetTitle')}
  message={t('install.forgetMessage', { path: installation.path })}
  confirmLabel={t('install.forget')}
  busy={forgetting}
  onconfirm={forget}
  oncancel={() => (confirmForget = false)}
/>
