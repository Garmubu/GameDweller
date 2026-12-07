<script lang="ts">
  import type { IndexerTestResult } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import { testSentence } from '$lib/utils/catalog';

  interface Props {
    result: IndexerTestResult | null;
    /** Kind of the tested indexer (`torznab` or `cardigann`). */
    kind: string;
  }

  let { result, kind }: Props = $props();
</script>

{#if result}
  <p class={['flex items-center gap-2 text-sm', result.ok ? 'text-success' : 'text-danger']}>
    <Icon name={result.ok ? 'check' : 'alert'} size={15} />
    {testSentence(kind, result)}
  </p>
{/if}
