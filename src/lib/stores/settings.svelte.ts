import { type AppInfo, type AppSettings, appApi, settingsApi, type Theme } from '$lib/api';
import { setLocale, t } from '$lib/i18n/index.svelte';
import { notify, notifyError } from '$lib/stores/toasts.svelte';

const defaults: AppSettings = {
  libraryDir: null,
  language: 'en',
  theme: 'dark',
  checkUpdatesOnStartup: true,
  allowInstallWithoutTest: false,
  sandboxInstallTimeoutSecs: 900,
  sandboxRunSecs: 180,
  sandboxIdleSecs: 120,
  minFreeSpaceMb: 100,
  afterInstall: 'keep',
  pathMappings: [],
  // Until the settings are loaded: the assistant is not shown by mistake.
  setupCompleted: true,
  gameCardLayout: 'landscape',
  hideProtectedReleases: false,
  crossSeed: { enabled: false, indexers: [], backfill: false },
  checkGameUpdates: true,
  showSexualContent: false,
};

export const appState = $state<{
  settings: AppSettings;
  info: AppInfo | null;
  ready: boolean;
}>({
  settings: { ...defaults },
  info: null,
  ready: false,
});

let mediaQuery: MediaQueryList | null = null;

function resolveTheme(theme: Theme): 'dark' | 'light' {
  if (theme !== 'system') return theme;
  return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}

function applyTheme(theme: Theme): void {
  document.documentElement.dataset.theme = resolveTheme(theme);
  if (theme === 'system' && mediaQuery === null) {
    mediaQuery = window.matchMedia('(prefers-color-scheme: light)');
    mediaQuery.addEventListener('change', () => {
      if (appState.settings.theme === 'system') {
        document.documentElement.dataset.theme = resolveTheme('system');
      }
    });
  }
}

function apply(settings: AppSettings): void {
  setLocale(settings.language);
  applyTheme(settings.theme);
}

/** Loads settings and application information. Called once by the root layout. */
export async function loadAppState(): Promise<void> {
  const [settings, info] = await Promise.all([settingsApi.get(), appApi.info()]);
  appState.settings = settings;
  appState.info = info;
  apply(settings);
  appState.ready = true;
}

/** Saves a partial change of the settings. */
export async function saveSettings(patch: Partial<AppSettings>): Promise<AppSettings> {
  const saved = await settingsApi.update({ ...appState.settings, ...patch });
  appState.settings = saved;
  apply(saved);
  return saved;
}

/** Saves part of the settings and confirms it in a notification (or shows the error). */
export async function saveSettingsWithNotice(patch: Partial<AppSettings>): Promise<boolean> {
  try {
    await saveSettings(patch);
    notify('success', t('common.saved'));
    return true;
  } catch (error) {
    notifyError(error);
    return false;
  }
}
