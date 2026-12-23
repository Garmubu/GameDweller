<script lang="ts">
  import type { Screenshot } from '$lib/api';

  interface Props {
    screenshots: Screenshot[];
    /** Taller pictures, for a full page. */
    large?: boolean;
    /** A picture was clicked: address of its full size. */
    onzoom: (url: string) => void;
  }

  let { screenshots, large = false, onzoom }: Props = $props();
</script>

<div class={['flex overflow-x-auto pb-2', large ? 'gap-3' : 'gap-2']}>
  {#each screenshots as shot (shot.full)}
    <button
      class="shrink-0 overflow-hidden rounded-lg border border-line hover:border-accent"
      onclick={() => onzoom(shot.full)}
    >
      <img src={shot.thumbnail} alt="" loading="lazy" class={['w-auto', large ? 'h-36' : 'h-28']} />
    </button>
  {/each}
</div>
