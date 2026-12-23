<script lang="ts">
  import type { IndexerTestResult } from '$lib/api';
  import ResultLine from '$lib/components/ResultLine.svelte';
  import { testSentence } from '$lib/utils/catalog';

  interface Props {
    result: IndexerTestResult | null;
    /** Kind of the tested indexer (`torznab` or `cardigann`). */
    kind: string;
    compact?: boolean;
    class?: string;
  }

  let { result, kind, compact = false, class: extra = '' }: Props = $props();
</script>

{#if result}
  <ResultLine ok={result.ok} message={testSentence(kind, result)} {compact} class={extra} />
{/if}
