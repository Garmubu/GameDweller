<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import type { Update } from '@tauri-apps/plugin-updater';

  import { appApi, type CardLayout, type Language, type Theme } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import ClientSettings from '$lib/components/settings/ClientSettings.svelte';
  import CrossSeedSettings from '$lib/components/settings/CrossSeedSettings.svelte';
  import GamesSettings from '$lib/components/settings/GamesSettings.svelte';
  import IgdbSettings from '$lib/components/settings/IgdbSettings.svelte';
  import SecuritySettings from '$lib/components/settings/SecuritySettings.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { LANGUAGES, t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings, saveSettingsWithNotice } from '$lib/stores/settings.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';
  import { rememberStep } from '$lib/utils/setup';
  import { checkForUpdate, installUpdate } from '$lib/utils/updates';
  import { errorMessage } from '$lib/utils/errors';

  type Tab = 'general' | 'games' | 'client' | 'services' | 'security' | 'about';
  const tabs: Tab[] = ['general', 'games', 'client', 'services', 'security', 'about'];
  /** The cross-seed section reads the chosen client again after it changes. */
  let clientSaves = $state(0);
  const REPOSITORY_URL = 'https://github.com/Garmubu/GameDweller';

  let tab = $state<Tab>('general');
  let checking = $state(false);
  let installing = $state(false);
  let update = $state<Update | null>(null);
  let updateMessage = $state<string | null>(null);

  async function restartSetup() {
    rememberStep(0);
    try {
      await saveSettings({ setupCompleted: false });
      await goto(resolve('/setup'));
    } catch (error) {
      notifyError(error);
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
      updateMessage = t('settings.about.checkFailed', { error: errorMessage(error) });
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
      notifyError(error);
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
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <div class="text-sm font-medium">{t('setup.restartTitle')}</div>
          <p class="mt-0.5 text-xs text-subtle">{t('setup.restartHelp')}</p>
        </div>
        <button class="btn btn-sm" onclick={restartSetup}>
          <Icon name="refresh" size={14} />
          {t('setup.restart')}
        </button>
      </div>
      <div class="grid grid-cols-2 gap-6">
        <div>
          <label class="label" for="language">{t('settings.general.language')}</label>
          <select
            id="language"
            class="input"
            value={appState.settings.language}
            onchange={(event) => saveSettingsWithNotice({ language: event.currentTarget.value as Language })}
          >
            {#each LANGUAGES as language (language.id)}
              <option value={language.id}>{language.name}</option>
            {/each}
          </select>
        </div>
        <div>
          <label class="label" for="theme">{t('settings.general.theme')}</label>
          <select
            id="theme"
            class="input"
            value={appState.settings.theme}
            onchange={(event) => saveSettingsWithNotice({ theme: event.currentTarget.value as Theme })}
          >
            <option value="dark">{t('settings.general.themes.dark')}</option>
            <option value="light">{t('settings.general.themes.light')}</option>
            <option value="system">{t('settings.general.themes.system')}</option>
          </select>
        </div>
        <div>
          <label class="label" for="card-layout">{t('cards.layout')}</label>
          <select
            id="card-layout"
            class="input"
            value={appState.settings.gameCardLayout}
            onchange={(event) =>
              saveSettingsWithNotice({ gameCardLayout: event.currentTarget.value as CardLayout })}
          >
            <option value="landscape">{t('cards.landscape')}</option>
            <option value="portrait">{t('cards.portrait')}</option>
          </select>
        </div>
      </div>
    </section>
  {:else if tab === 'games'}
    <GamesSettings />
  {:else if tab === 'client'}
    <div class="space-y-6">
      <ClientSettings onsaved={() => (clientSaves += 1)} />
      {#key clientSaves}<CrossSeedSettings />{/key}
    </div>
  {:else if tab === 'services'}
    <IgdbSettings />
  {:else if tab === 'security'}
    <SecuritySettings />
  {:else}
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
            onchange={(event) => saveSettingsWithNotice({ checkUpdatesOnStartup: event.currentTarget.checked })}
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
  {/if}
</div>
