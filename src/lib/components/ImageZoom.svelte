<script lang="ts">
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    /** Image shown full screen, or `null` when nothing is zoomed. */
    src: string | null;
    onclose: () => void;
  }

  let { src, onclose }: Props = $props();

  function onkeydown(event: KeyboardEvent) {
    if (src && event.key === 'Escape') {
      event.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window {onkeydown} />

{#if src}
  <button
    class="fixed inset-0 z-50 flex cursor-zoom-out items-center justify-center bg-black/85 p-8"
    onclick={onclose}
    aria-label={t('common.close')}
  >
    <img {src} alt="" class="max-h-full max-w-full rounded-lg shadow-panel" />
  </button>
{/if}
