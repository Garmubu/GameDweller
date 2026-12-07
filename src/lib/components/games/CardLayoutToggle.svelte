<script lang="ts">
  import type { CardLayout } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings } from '$lib/stores/settings.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';

  const LAYOUTS: CardLayout[] = ['landscape', 'portrait'];

  async function choose(layout: CardLayout) {
    if (layout === appState.settings.gameCardLayout) return;
    try {
      await saveSettings({ gameCardLayout: layout });
    } catch (error) {
      notifyError(error);
    }
  }
</script>

<div class="flex rounded-lg border border-line p-0.5" role="group" aria-label={t('cards.layout')}>
  {#each LAYOUTS as layout (layout)}
    <button
      class={[
        'rounded-md px-2 py-1.5',
        appState.settings.gameCardLayout === layout ? 'bg-hover text-fg' : 'text-subtle hover:text-fg',
      ]}
      onclick={() => choose(layout)}
      aria-pressed={appState.settings.gameCardLayout === layout}
      aria-label={t(`cards.${layout}`)}
      title={t(`cards.${layout}`)}
    >
      <Icon name={layout} size={16} />
    </button>
  {/each}
</div>
