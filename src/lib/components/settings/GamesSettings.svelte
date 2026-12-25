<script lang="ts">
  import { onMount } from 'svelte';

  import {
    type AfterInstall,
    type AppSettings,
    type BackupsOverview,
    installApi,
    libraryApi,
    type ScanReport,
    type UnknownFolder,
    updatesApi,
    type UpdatesOverview,
  } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import CheckField from '$lib/components/CheckField.svelte';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import AssociateFolderDialog from '$lib/components/games/AssociateFolderDialog.svelte';
  import GamesFolderField from '$lib/components/games/GamesFolderField.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import Toggle from '$lib/components/Toggle.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { appState, saveSettingsWithNotice } from '$lib/stores/settings.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { translateError } from '$lib/utils/errors';
  import { formatBytes, formatDateTime } from '$lib/utils/format';

  let folder = $state(appState.settings.libraryDir ?? '');
  let freeSpace = $state(appState.settings.minFreeSpaceMb);
  let sexualContent = $state(appState.settings.showSexualContent);
  let mappings = $state(appState.settings.pathMappings.map((m) => `${m.remote} => ${m.local}`).join('\n'));
  let report = $state<ScanReport | null>(null);
  let associating = $state<UnknownFolder | null>(null);
  let saving = $state(false);
  let backups = $state<BackupsOverview | null>(null);
  let updates = $state<UpdatesOverview | null>(null);
  let confirmDelete = $state(false);
  let deleting = $state(false);

  async function loadBackups() {
    try {
      backups = await installApi.backups();
    } catch {
      backups = null;
    }
  }

  async function deleteBackups() {
    deleting = true;
    try {
      const freed = await installApi.deleteBackups();
      notify('success', t('update.backupsDeleted', { size: formatBytes(freed, getLocale()) }));
      await loadBackups();
    } catch (error) {
      notifyError(error);
    } finally {
      deleting = false;
      confirmDelete = false;
    }
  }

  async function save(patch: Partial<AppSettings>) {
    saving = true;
    try {
      return await saveSettingsWithNotice(patch);
    } finally {
      saving = false;
    }
  }

  async function saveFolder(path: string, error: string | null) {
    if (error) return;
    const libraryDir = path === appState.info?.defaultLibraryDir ? null : path;
    if (libraryDir === appState.settings.libraryDir) return;
    await save({ libraryDir });
  }

  async function saveSexualContent() {
    if (!(await save({ showSexualContent: sexualContent }))) sexualContent = appState.settings.showSexualContent;
  }

  function saveMappings() {
    const pathMappings = mappings
      .split('\n')
      .map((line) => line.split('=>').map((part) => part.trim()))
      .filter((parts) => parts.length === 2 && parts[0] && parts[1])
      .map((parts) => ({ remote: parts[0] ?? '', local: parts[1] ?? '' }));
    void save({ pathMappings });
  }

  async function scan() {
    try {
      const started = await libraryApi.scanStart();
      if (!started) notify('info', t('games.scanRunning'));
    } catch (error) {
      notifyError(error);
    }
  }

  onMount(() => {
    void loadBackups();
    void updatesApi.overview().then((value) => (updates = value)).catch(() => {});
    void libraryApi.scanReport().then((value) => (report = value)).catch(() => {});
    return onEvent('scan-changed', (value) => (report = value));
  });
</script>

<section class="card space-y-6 p-6">
  <div>
    <label class="label" for="games-folder">{t('games.folder')}</label>
    <GamesFolderField bind:value={folder} placeholder={appState.info?.defaultLibraryDir ?? ''} onchecked={saveFolder} />
    <p class="mt-1.5 text-xs text-subtle">{t('games.folderHelp')}</p>
  </div>

  <div class="rounded-xl border border-line bg-elevated p-4 text-sm">
    <p class="flex gap-2">
      <Icon name="info" size={15} class="mt-0.5 shrink-0 text-info" />
      <span>{t('games.scanCallout')}</span>
    </p>
    <div class="mt-3 flex flex-wrap items-center gap-3">
      <button class="btn btn-sm" onclick={scan} disabled={report?.running}>
        {#if report?.running}<Spinner size={13} />{:else}<Icon name="search" size={14} />{/if}
        {t('games.scan')}
      </button>
      {#if report?.running}
        <span class="text-xs text-muted">{t('games.scanning')}</span>
      {:else if report?.finishedAt}
        <span class="text-xs text-muted">
          {t('games.lastScan', { date: formatDateTime(report.finishedAt, getLocale()) })}
        </span>
      {/if}
    </div>
    {#if report && !report.running && report.finishedAt}
      <ul class="mt-3 space-y-1 text-xs">
        <li>{t('games.report.summary', {
          added: report.added.length,
          linked: report.linked,
          missing: report.missing.length,
          unknown: report.unknown.length,
        })}</li>
        {#if report.added.length > 0}
          <li class="text-success">{t('games.report.added', { titles: report.added.join(', ') })}</li>
        {/if}
        {#if report.missing.length > 0}
          <li class="text-warning">{t('games.report.missing', { titles: report.missing.join(', ') })}</li>
        {/if}
        {#each report.errors as error, index (index)}
          <li class="text-danger">
            {error.folder ? `${error.folder}: ` : ''}{translateError(error.code, error.message, error.detail)}
          </li>
        {/each}
      </ul>
      {#if report.unknown.length > 0}
        <div class="mt-3">
          <div class="text-xs font-semibold text-muted">{t('games.report.unknownTitle')}</div>
          <ul class="mt-1 divide-y divide-line rounded-lg border border-line bg-panel">
            {#each report.unknown as unknown (unknown.path)}
              <li class="flex items-center gap-3 px-3 py-2">
                <Icon name="folder" size={14} class="shrink-0 text-subtle" />
                <span class="min-w-0 flex-1 truncate font-mono text-xs" title={unknown.path}>{unknown.name}</span>
                <button class="btn btn-sm" onclick={() => (associating = unknown)}>{t('games.associate')}</button>
              </li>
            {/each}
          </ul>
        </div>
      {/if}
    {/if}
  </div>

  <div class="grid grid-cols-2 gap-6">
    <div>
      <label class="label" for="free-space">{t('games.freeSpace')}</label>
      <input
        id="free-space"
        class="input"
        type="number"
        min="0"
        step="100"
        bind:value={freeSpace}
        onchange={() => void save({ minFreeSpaceMb: Math.max(0, Math.round(Number(freeSpace) || 0)) })}
      />
      <p class="mt-1.5 text-xs text-subtle">{t('games.freeSpaceHelp')}</p>
    </div>
    <div>
      <label class="label" for="after-install">{t('games.afterInstall')}</label>
      <select
        id="after-install"
        class="input"
        value={appState.settings.afterInstall}
        onchange={(event) => void save({ afterInstall: event.currentTarget.value as AfterInstall })}
      >
        <option value="keep">{t('games.afterInstallOptions.keep')}</option>
        <option value="remove_torrent">{t('games.afterInstallOptions.remove_torrent')}</option>
        <option value="remove_torrent_and_files">{t('games.afterInstallOptions.remove_torrent_and_files')}</option>
      </select>
      <p class="mt-1.5 text-xs text-subtle">{t('games.afterInstallHelp')}</p>
    </div>
  </div>

  <CheckField
    bind:checked={sexualContent}
    label={t('games.sexualContent')}
    hint={t('games.sexualContentHelp')}
    onchange={saveSexualContent}
  />

  <div>
    <h3 class="label">{t('update.section')}</h3>
    <div class="flex items-center gap-3 text-sm">
      <Toggle
        checked={appState.settings.checkGameUpdates}
        label={t('update.auto')}
        onchange={(checkGameUpdates) => void save({ checkGameUpdates })}
      />
      <span>{t('update.auto')}</span>
    </div>
    <p class="mt-1.5 text-xs text-subtle">
      {t('update.autoHelp')}
      {#if updates && updates.games > 0 && updates.indexers > 0}
        {t('update.autoRequests', { games: updates.games, indexers: updates.indexers, requests: updates.weeklyRequests })}
      {/if}
    </p>
  </div>

  <div>
    <h3 class="label">{t('update.backups')}</h3>
    <div class="flex flex-wrap items-center gap-3 text-sm">
      <span>
        {backups && backups.games > 0
          ? t('update.backupsSize', { count: backups.games, size: formatBytes(backups.size, getLocale()) })
          : t('update.noBackups')}
      </span>
      {#if backups && backups.games > 0}
        <button class="btn btn-sm" onclick={() => (confirmDelete = true)}>
          <Icon name="trash" size={14} />
          {t('update.deleteBackups')}
        </button>
      {/if}
    </div>
    <p class="mt-1.5 text-xs text-subtle">{t('update.backupsHelp', { days: backups?.retentionDays ?? 14 })}</p>
  </div>

  <div>
    <label class="label" for="path-mappings">{t('games.pathMappings')}</label>
    <textarea
      id="path-mappings"
      class="input min-h-20 font-mono text-xs"
      placeholder="/downloads => D:\Torrents"
      bind:value={mappings}
      onchange={saveMappings}
      disabled={saving}
    ></textarea>
    <p class="mt-1.5 text-xs text-subtle">{t('games.pathMappingsHelp')}</p>
  </div>
</section>

<ConfirmDialog
  open={confirmDelete}
  title={t('update.deleteBackupsTitle')}
  message={t('update.deleteBackupsMessage')}
  confirmLabel={t('update.deleteBackups')}
  danger
  busy={deleting}
  onconfirm={deleteBackups}
  oncancel={() => (confirmDelete = false)}
/>

<AssociateFolderDialog
  folder={associating}
  onclose={() => (associating = null)}
  onassociated={(done) => {
    associating = null;
    if (report) report = { ...report, unknown: report.unknown.filter((u) => u.path !== done.path) };
  }}
/>
