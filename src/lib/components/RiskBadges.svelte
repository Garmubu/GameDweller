<script lang="ts">
  import type { RiskFlag, Severity } from '$lib/api';
  import { getLocale, t, tOr } from '$lib/i18n/index.svelte';
  import { formatBytes } from '$lib/utils/format';

  import Icon from './Icon.svelte';

  interface Props {
    flags: RiskFlag[];
    /** Show the messages instead of compact icons. */
    detailed?: boolean;
  }

  let { flags, detailed = false }: Props = $props();

  const colors: Record<Severity, string> = {
    info: 'text-info bg-info/10',
    medium: 'text-warning bg-warning/10',
    high: 'text-danger bg-danger/10',
    critical: 'text-white bg-danger',
  };

  function message(flag: RiskFlag): string {
    const params: Record<string, string | number> = {};
    for (const [key, value] of Object.entries(flag.params ?? {})) {
      if (typeof value === 'number') {
        params[key] = key === 'size' || key === 'median' ? formatBytes(value, getLocale()) : value;
      } else if (typeof value === 'string') {
        params[key] = value;
      } else if (Array.isArray(value)) {
        params[key] = value.join(', ');
      }
    }
    return tOr(`risk.${flag.code}`, flag.code, params);
  }
</script>

{#if flags.length === 0}
  {#if !detailed}<span class="text-subtle">—</span>{/if}
{:else if detailed}
  <ul class="space-y-1.5">
    {#each flags as flag, index (index)}
      <li class={['flex items-start gap-2 rounded-lg px-2.5 py-1.5 text-sm', colors[flag.severity]]}>
        <Icon name="alert" size={15} class="mt-0.5 shrink-0" />
        <span><strong class="font-semibold">{t(`severity.${flag.severity}`)}</strong> — {message(flag)}</span>
      </li>
    {/each}
  </ul>
{:else}
  <div class="flex flex-wrap gap-1">
    {#each flags as flag, index (index)}
      <span
        class={['inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] font-semibold', colors[flag.severity]]}
        title={message(flag)}
      >
        <Icon name="alert" size={12} />
        {tOr(`riskShort.${flag.code}`, flag.code)}
      </span>
    {/each}
  </div>
{/if}
