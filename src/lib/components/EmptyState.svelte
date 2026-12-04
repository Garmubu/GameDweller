<script lang="ts">
  import type { Snippet } from 'svelte';

  import Icon, { type IconName } from './Icon.svelte';

  interface Props {
    icon: IconName;
    title: string;
    description?: string;
    children?: Snippet;
  }

  let { icon, title, description, children }: Props = $props();
</script>

<div
  class="flex flex-col items-center justify-center rounded-xl border border-dashed border-line px-6 py-16 text-center"
>
  <div class="mb-4 rounded-2xl bg-elevated p-4 text-muted">
    <Icon name={icon} size={30} />
  </div>
  <h2 class="text-base font-semibold">{title}</h2>
  {#if description}
    <p class="mt-1.5 max-w-md text-sm text-muted">{description}</p>
  {/if}
  {#if children}
    <div class="mt-5 flex flex-wrap justify-center gap-2">{@render children()}</div>
  {/if}
</div>
