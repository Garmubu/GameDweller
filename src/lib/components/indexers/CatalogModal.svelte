<script lang="ts">
  import Modal from '$lib/components/Modal.svelte';
  import { t } from '$lib/i18n/index.svelte';

  import CatalogBrowser, { type CatalogChoice } from './CatalogBrowser.svelte';

  interface Props {
    open: boolean;
    onclose: () => void;
    onpick: (choice: CatalogChoice) => void;
    /** Definitions offered first (public game sites). */
    suggested?: readonly string[];
    /** Definitions already configured: marked as added. */
    added?: string[];
  }

  let { open, onclose, onpick, suggested = [], added = [] }: Props = $props();
</script>

<Modal {open} {onclose} title={t('catalog.title')} size="max-w-3xl">
  <div class="px-5 py-4">
    {#if open}
      <CatalogBrowser {onpick} {suggested} {added} />
    {/if}
  </div>
</Modal>
