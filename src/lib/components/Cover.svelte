<script lang="ts">
  import Icon from './Icon.svelte';

  interface Props {
    /** Candidate image URLs, tried in order until one loads. */
    sources: (string | null | undefined)[];
    alt: string;
    class?: string;
    /** Draw a fallback (non-vertical) image letterboxed on a blurred copy of itself. */
    letterbox?: boolean;
  }

  let { sources, alt, class: className = '', letterbox = true }: Props = $props();

  const urls = $derived(sources.filter((url): url is string => !!url));
  let failed = $state<string[]>([]);
  const current = $derived(urls.find((url) => !failed.includes(url)) ?? null);
  const isFallback = $derived(current !== null && current !== urls[0]);

  function onError() {
    if (current) {
      failed = [...failed, current];
    }
  }
</script>

<div class={['relative overflow-hidden bg-elevated', className]}>
  {#if current}
    {#if isFallback && letterbox}
      <img
        src={current}
        alt=""
        aria-hidden="true"
        class="absolute inset-0 h-full w-full scale-125 object-cover opacity-50 blur-xl"
      />
      <img
        src={current}
        {alt}
        loading="lazy"
        decoding="async"
        class="relative h-full w-full object-contain"
        onerror={onError}
      />
    {:else}
      <img
        src={current}
        {alt}
        loading="lazy"
        decoding="async"
        class="h-full w-full object-cover"
        onerror={onError}
      />
    {/if}
  {:else}
    <div
      class="flex h-full w-full flex-col items-center justify-center gap-2 bg-gradient-to-br from-elevated to-hover p-3 text-center"
    >
      <Icon name="gamepad" size={28} class="text-subtle" />
      <span class="line-clamp-3 text-xs font-medium text-muted">{alt}</span>
    </div>
  {/if}
</div>
