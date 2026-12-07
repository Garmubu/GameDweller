<script lang="ts">
  import type { Verdict } from '$lib/api';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    verdict: Verdict;
    kind: 'static' | 'sandbox';
    large?: boolean;
  }

  let { verdict, kind, large = false }: Props = $props();

  const styles: Record<Verdict, { box: string; dot: string }> = {
    running: { box: 'bg-accent/10 text-accent-strong', dot: 'bg-accent' },
    malicious: { box: 'bg-danger/15 text-danger', dot: 'bg-danger' },
    suspicious: { box: 'bg-warning/15 text-warning', dot: 'bg-warning' },
    nothing_detected: { box: 'bg-elevated text-fg', dot: 'bg-white ring-1 ring-line' },
    incomplete: { box: 'bg-warning/10 text-warning', dot: 'bg-subtle' },
    error: { box: 'bg-danger/10 text-danger', dot: 'bg-subtle' },
  };
</script>

<span
  class={[
    'inline-flex items-center gap-2 rounded-lg font-semibold',
    large ? 'px-3 py-1.5 text-sm' : 'px-2 py-0.5 text-xs',
    styles[verdict].box,
  ]}
>
  {#if verdict === 'running'}
    <Spinner size={large ? 14 : 12} />
  {:else}
    <span class={['inline-block rounded-full', large ? 'h-3 w-3' : 'h-2 w-2', styles[verdict].dot]}></span>
  {/if}
  {t(`verdict.${kind}.${verdict}`)}
</span>
