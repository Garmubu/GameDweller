<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import type { Update } from '@tauri-apps/plugin-updater';

  import { appApi, type Language, type Theme, toApiError } from '$lib/api';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import ClientSettings from '$lib/components/settings/ClientSettings.svelte';
  import IgdbSettings from '$lib/components/settings/IgdbSettings.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings } from '$lib/stores/settings.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { checkForUpdate, installUpdate } from '$lib/utils/updates';

  type Tab = 'general' | 'client' | 'services' | 'security' | 'about';
  const tabs: Tab[] = ['general', 'client', 'services', 'security', 'about'];
  const REPOSITORY_URL = 'https://github.com/Garmubu/GameDweller';

  let tab = $state<Tab>('general');
  let checking = $state(false);
  let installing = $state(false);
  let update = $state<Update | null>(null);
  let updateMessage = $state<string | null>(null);

  async function save(patch: Parameters<typeof saveSettings>[0]) {
    try {
      await saveSettings(patch);
      notify('success', t('common.saved'));
    } catch (error) {
      notify('error', toApiError(error).message);
    }
  }

  async function browseLibrary() {
    const selected = await open({
      directory: true,
      multiple: false,
      defaultPath: appState.settings.libraryDir ?? appState.info?.defaultLibraryDir,
    });
    if (typeof selected === 'string') {
      await save({ libraryDir: selected });
    }
  }

  async function check() {
    checking = true;
    updateMessage = null;
    try {
      update = await checkForUpdate();
      updateMessage = update
        ? t('settings.about.updateAvailable', { version: update.version })
        : t('settings.about.upToDate');
    } catch (error) {
      updateMessage = t('settings.about.checkFailed', { error: toApiError(error).message });
    } finally {
      checking = false;
    }
  }

  async function install() {
    if (!update) return;
    installing = true;
    try {
      await installUpdate(update);
    } catch (error) {
      installing = false;
      notify('error', toApiError(error).message);
    }
  }
</script>

<div class="mx-auto max-w-4xl px-8 py-7">
  <PageHeader title={t('settings.title')} />

  <div class="mb-6 flex gap-1 border-b border-line" role="tablist">
    {#each tabs as item (item)}
      <button
        role="tab"
        aria-selected={tab === item}
        class={[
          '-mb-px border-b-2 px-4 py-2.5 text-sm font-medium transition-colors',
          tab === item
            ? 'border-accent text-fg'
            : 'border-transparent text-muted hover:text-fg',
        ]}
        onclick={() => (tab = item)}
      >
        {t(`settings.tabs.${item}`)}
      </button>
    {/each}
  </div>

  {#if tab === 'general'}
    <section class="card space-y-6 p-6">
      <div>
        <label class="label" for="library-dir">{t('settings.general.libraryDir')}</label>
        <div class="flex gap-2">
          <input
            id="library-dir"
            class="input font-mono"
            readonly
            value={appState.settings.libraryDir ?? appState.info?.defaultLibraryDir ?? ''}
          />
          <button class="btn" onclick={browseLibrary}>
            <Icon name="folder" size={16} />
            {t('common.browse')}
          </button>
        </div>
        <p class="mt-1.5 text-xs text-subtle">{t('settings.general.libraryDirHelp')}</p>
      </div>

      <div class="grid grid-cols-2 gap-6">
        <div>
          <label class="label" for="language">{t('settings.general.language')}</label>
          <select
            id="language"
            class="input"
            value={appState.settings.language}
            onchange={(event) => save({ language: event.currentTarget.value as Language })}
          >
            <option value="fr">{t('settings.general.languages.fr')}</option>
            <option value="en">{t('settings.general.languages.en')}</option>
          </select>
        </div>
        <div>
          <label class="label" for="theme">{t('settings.general.theme')}</label>
          <select
            id="theme"
            class="input"
            value={appState.settings.theme}
            onchange={(event) => save({ theme: event.currentTarget.value as Theme })}
          >
            <option value="dark">{t('settings.general.themes.dark')}</option>
            <option value="light">{t('settings.general.themes.light')}</option>
            <option value="system">{t('settings.general.themes.system')}</option>
          </select>
        </div>
      </div>
    </section>
  {:else if tab === 'client'}
    <ClientSettings />
  {:else if tab === 'services'}
    <IgdbSettings />
  {:else if tab === 'about'}
    <section class="card space-y-6 p-6">
      <div class="flex items-center gap-4">
        <img src="/favicon.png" alt="" class="h-14 w-14" />
        <div>
          <div class="text-lg font-semibold">GameDweller</div>
          <div class="text-sm text-muted">
            {t('settings.about.version', { version: appState.info?.version ?? '—' })}
          </div>
        </div>
      </div>

      <div class="space-y-3">
        <div class="flex flex-wrap items-center gap-3">
          <button class="btn" onclick={check} disabled={checking || installing}>
            {#if checking}<Spinner size={16} />{:else}<Icon name="refresh" size={16} />{/if}
            {t('settings.about.checkUpdates')}
          </button>
          {#if update}
            <button class="btn btn-primary" onclick={install} disabled={installing}>
              {#if installing}<Spinner size={16} class="text-accent-fg" />{/if}
              {installing ? t('settings.about.installing') : t('settings.about.install')}
            </button>
          {/if}
          {#if updateMessage}
            <span class="text-sm text-muted">{updateMessage}</span>
          {/if}
        </div>
        <label class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            checked={appState.settings.checkUpdatesOnStartup}
            onchange={(event) => save({ checkUpdatesOnStartup: event.currentTarget.checked })}
          />
          {t('settings.about.checkOnStartup')}
        </label>
      </div>

      <dl class="grid grid-cols-[10rem_1fr] gap-x-4 gap-y-2 text-sm">
        <dt class="text-muted">{t('settings.about.dataDir')}</dt>
        <dd class="font-mono text-xs break-all">{appState.info?.dataDir}</dd>
        <dt class="text-muted">{t('settings.about.logDir')}</dt>
        <dd class="flex flex-wrap items-center gap-2">
          <span class="font-mono text-xs break-all">{appState.info?.logDir}</span>
          <button class="btn btn-sm" onclick={() => appApi.openLogFolder()}>
            <Icon name="folder" size={14} />
            {t('settings.about.openLogs')}
          </button>
        </dd>
      </dl>

      <div class="space-y-2 border-t border-line pt-5 text-sm text-muted">
        <p>{t('settings.about.license')}</p>
        <p>{t('settings.about.disclaimer')}</p>
        <button class="btn btn-sm" onclick={() => openUrl(REPOSITORY_URL)}>
          <Icon name="external" size={14} />
          {t('settings.about.source')}
        </button>
      </div>
    </section>
  {:else}
    <EmptyState icon="settings" title={t(`settings.tabs.${tab}`)} description={t('common.comingSoon')} />
  {/if}
</div>
