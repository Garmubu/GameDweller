<script lang="ts" generics="T">
  import { type Snippet, untrack } from 'svelte';

  interface Props {
    items: T[];
    /** Height of a row, in pixels. */
    itemHeight: number;
    /** Key of an item. */
    key: (item: T) => string | number;
    row: Snippet<[T, number]>;
    /** Called when the end of the list becomes visible (to load more). */
    onend?: () => void;
    /** Rows rendered above and below the visible area. */
    overscan?: number;
    class?: string;
  }

  let { items, itemHeight, key, row, onend, overscan = 8, class: className = '' }: Props = $props();

  let viewport = $state<HTMLDivElement | null>(null);
  let scrollTop = $state(0);
  let height = $state(600);

  const start = $derived(Math.max(0, Math.floor(scrollTop / itemHeight) - overscan));
  const end = $derived(Math.min(items.length, Math.ceil((scrollTop + height) / itemHeight) + overscan));
  const visible = $derived(items.slice(start, end));

  $effect(() => {
    if (onend && items.length > 0 && end >= items.length) {
      untrack(() => onend());
    }
  });

  function onscroll() {
    if (viewport) scrollTop = viewport.scrollTop;
  }
</script>

<div bind:this={viewport} bind:clientHeight={height} class={['overflow-y-auto', className]} {onscroll}>
  <div style:height={`${items.length * itemHeight}px`} class="relative">
    <div style:transform={`translateY(${start * itemHeight}px)`}>
      {#each visible as item, index (key(item))}
        <div style:height={`${itemHeight}px`}>
          {@render row(item, start + index)}
        </div>
      {/each}
    </div>
  </div>
</div>
