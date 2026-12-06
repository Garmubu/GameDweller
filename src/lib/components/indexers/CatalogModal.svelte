<script lang="ts">
  import Modal from '$lib/components/Modal.svelte';
  import { t } from '$lib/i18n/index.svelte';

  import CatalogBrowser, { type CatalogChoice } from './CatalogBrowser.svelte';

  interface Props {
    open: boolean;
    onclose: () => void;
    onpick: (choice: CatalogChoice) => void;
    /** Definitions offered first (first-launch assistant). */
    suggested?: string[];
  }

  let { open, onclose, onpick, suggested = [] }: Props = $props();
</script>

<Modal {open} {onclose} title={t('catalog.title')} size="max-w-3xl">
  <div class="px-5 py-4">
    {#if open}
      <CatalogBrowser {onpick} {suggested} />
    {/if}
  </div>
</Modal>
