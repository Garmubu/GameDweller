<script lang="ts">
  import '../app.css';

  import { onMount, type Snippet } from 'svelte';


  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import Toasts from '$lib/components/Toasts.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { trackInstallations } from '$lib/stores/installs.svelte';
  import { trackPrerequisites } from '$lib/stores/prerequisites.svelte';
  import { appState, loadAppState } from '$lib/stores/settings.svelte';
  import { trackTests } from '$lib/stores/tests.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { requestSearchFocus } from '$lib/stores/ui.svelte';
  import { ACTIVE_DOWNLOAD_STATES, type Download, downloadsApi } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import { checkForUpdate } from '$lib/utils/updates';

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();

  /** The first-launch assistant fills the window, without the sidebar. */
  const inSetup = $derived(page.url.pathname.startsWith('/setup'));

  // Until the assistant is completed, GameDweller opens on it.
  $effect(() => {
    if (appState.ready && !appState.settings.setupCompleted && !inSetup) {
      void goto(resolve('/setup'));
    }
  });
  let startupError = $state<string | null>(null);
  let activeDownloads = $state(0);

  function countActive(list: Download[]) {
    activeDownloads = list.filter((download) => ACTIVE_DOWNLOAD_STATES.includes(download.state)).length;
  }

  /** Ctrl+K opens the game search from anywhere. */
  function onKeydown(event: KeyboardEvent) {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      if (!window.location.pathname.startsWith('/discover')) {
        void goto(resolve('/discover'));
      }
      requestSearchFocus();
    }
  }

  onMount(() => {
    const unlistenReleased = onEvent('game-released', ({ id, title }) => {
      notify('success', t('game.released', { title }), {
        durationMs: 0,
        action: {
          label: t('game.searchNow'),
          run: () => void goto(resolve('/library/[id]', { id: String(id) })),
        },
      });
    });
    const unlistenUpdates = onEvent('update-found', ({ id, title, version }) => {
      notify('info', t('update.found', { title, version }), {
        durationMs: 0,
        action: {
          label: t('update.show'),
          run: () => void goto(resolve('/library/[id]', { id: String(id) })),
        },
      });
    });
    const unlisten = onEvent('downloads-changed', (list) => {
      if (list) {
        countActive(list);
      } else {
        void downloadsApi.list().then(countActive).catch(() => {});
      }
    });
    loadAppState()
      .then(async () => {
        if (appState.settings.checkUpdatesOnStartup) {
          const update = await checkForUpdate().catch(() => null);
          if (update) {
            notify('info', t('settings.about.updateAvailable', { version: update.version }), {
              durationMs: 0,
              action: {
                label: t('settings.about.install'),
                run: () => void goto(resolve('/settings')),
              },
            });
          }
        }
      })
      .catch((error: unknown) => {
        startupError = error instanceof Error ? error.message : String(error);
      });
    void downloadsApi.list().then(countActive).catch(() => {});
    const stopTracking = trackInstallations();
    const stopTests = trackTests();
    const stopPrerequisites = trackPrerequisites();
    return () => {
      unlisten();
      unlistenReleased();
      unlistenUpdates();
      stopTracking();
      stopTests();
      stopPrerequisites();
    };
  });
</script>

<svelte:window onkeydown={onKeydown} />

<div class="flex h-screen w-screen overflow-hidden bg-bg text-fg">
  {#if !inSetup}
    <Sidebar {activeDownloads} />
  {/if}
  <main class="relative min-w-0 flex-1 overflow-y-auto">
    {#if startupError}
      <div class="flex h-full items-center justify-center p-8">
        <div class="card max-w-lg p-6">
          <h1 class="text-lg font-semibold text-danger">{t('errors.generic')}</h1>
          <p class="mt-2 font-mono text-sm break-words text-muted">{startupError}</p>
        </div>
      </div>
    {:else if !appState.ready}
      <div class="flex h-full items-center justify-center">
        <Spinner size={28} />
      </div>
    {:else}
      {@render children()}
    {/if}
  </main>
</div>
<Toasts />
