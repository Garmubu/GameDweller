<script lang="ts">
  import { onMount } from 'svelte';

  import { listen } from '@tauri-apps/api/event';

  import { type AfterInstall, libraryApi, type ScanReport, type UnknownFolder } from '$lib/api';
  import AssociateFolderDialog from '$lib/components/games/AssociateFolderDialog.svelte';
  import GamesFolderField from '$lib/components/games/GamesFolderField.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings } from '$lib/stores/settings.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage, translateError } from '$lib/utils/errors';
  import { formatDateTime } from '$lib/utils/format';

  let folder = $state(appState.settings.libraryDir ?? '');
  let freeSpace = $state(appState.settings.minFreeSpaceMb);
  let mappings = $state(appState.settings.pathMappings.map((m) => `${m.remote} => ${m.local}`).join('\n'));
  let report = $state<ScanReport | null>(null);
  let associating = $state<UnknownFolder | null>(null);
  let saving = $state(false);

  async function save(patch: Parameters<typeof saveSettings>[0]) {
    saving = true;
    try {
      await saveSettings(patch);
      notify('success', t('common.saved'));
      return true;
    } catch (error) {
      notify('error', errorMessage(error));
      return false;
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
      notify('error', errorMessage(error));
    }
  }

  onMount(() => {
    void libraryApi.scanReport().then((value) => (report = value)).catch(() => {});
    const unlisten = listen<ScanReport>('scan-changed', (event) => {
      report = event.payload;
    });
    return () => {
      void unlisten.then((stop) => stop());
    };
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

<AssociateFolderDialog
  folder={associating}
  onclose={() => (associating = null)}
  onassociated={(done) => {
    associating = null;
    if (report) report = { ...report, unknown: report.unknown.filter((u) => u.path !== done.path) };
  }}
/>
