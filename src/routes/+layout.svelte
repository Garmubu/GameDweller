<script lang="ts">
  import '../app.css';

  import { onMount, type Snippet } from 'svelte';

  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import Toasts from '$lib/components/Toasts.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { appState, loadAppState } from '$lib/stores/settings.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { requestSearchFocus } from '$lib/stores/ui.svelte';
  import { checkForUpdate } from '$lib/utils/updates';

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();
  let startupError = $state<string | null>(null);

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
  });
</script>

<svelte:window onkeydown={onKeydown} />

<div class="flex h-screen w-screen overflow-hidden bg-bg text-fg">
  <Sidebar />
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
