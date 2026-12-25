<script lang="ts">
  import Modal from '$lib/components/Modal.svelte';
  import { t } from '$lib/i18n/index.svelte';

  import CatalogBrowser, { type CatalogChoice } from './CatalogBrowser.svelte';

  interface Props {
    open: boolean;
    onclose: () => void;
    onpick: (choice: CatalogChoice) => void;
    /** Definitions already configured: marked as added. */
    added: string[];
  }

  let { open, onclose, onpick, added }: Props = $props();
</script>

<Modal {open} {onclose} title={t('indexers.add')} size="max-w-[1700px]">
  <div class="px-5 py-5">
    {#if open}
      <CatalogBrowser {onpick} {added} />
    {/if}
  </div>
</Modal>
