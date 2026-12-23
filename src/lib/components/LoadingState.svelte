<script lang="ts">
  import Spinner from './Spinner.svelte';

  interface Props {
    /** Why the content could not be read, shown in place of the spinner. */
    error: string | null;
  }

  let { error }: Props = $props();
</script>

{#if error}
  <p class="rounded-lg bg-danger/10 px-3 py-2 text-sm text-danger">{error}</p>
{:else}
  <div class="flex justify-center py-6"><Spinner size={20} /></div>
{/if}
