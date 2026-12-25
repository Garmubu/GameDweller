<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    label: string;
    /** Identifier of the input; without it, the label is a simple title (several inputs). */
    id?: string;
    hint?: string;
    children: Snippet;
  }

  let { label, id, hint, children }: Props = $props();
</script>

<div>
  {#if id}
    <label class="label" for={id}>{label}</label>
  {:else}
    <p class="label">{label}</p>
  {/if}
  {@render children()}
  {#if hint}<p class="mt-1.5 text-xs text-muted">{hint}</p>{/if}
</div>
