<script lang="ts">
  import type { Detection, RuleDescription, Severity } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import { getLocale, t, tOr } from '$lib/i18n/index.svelte';
  import { formatBytes } from '$lib/utils/format';

  interface Props {
    detections: Detection[];
    /** Descriptions of the sandbox rules, shipped with the report. */
    descriptions?: Record<string, RuleDescription>;
  }

  let { detections, descriptions = {} }: Props = $props();

  function describe(detection: Detection): string {
    const description = descriptions[detection.rule];
    if (description) {
      return getLocale() === 'en' ? description.en : description.fr;
    }
    return tOr(`detection.${detection.rule}`, detection.rule, params(detection));
  }

  const order: Record<Severity, number> = { critical: 0, high: 1, medium: 2, info: 3 };
  const sorted = $derived([...detections].sort((a, b) => order[a.severity] - order[b.severity]));

  const colors: Record<Severity, string> = {
    critical: 'border-danger/50 bg-danger/10 text-danger',
    high: 'border-danger/30 bg-danger/5 text-danger',
    medium: 'border-warning/30 bg-warning/5 text-warning',
    info: 'border-line bg-elevated text-muted',
  };

  function params(detection: Detection): Record<string, string | number> {
    const result: Record<string, string | number> = {};
    for (const [key, value] of Object.entries(detection.evidence ?? {})) {
      if (typeof value === 'number') {
        result[key] = key === 'size' || key === 'declared' ? formatBytes(value, getLocale()) : value;
      } else if (typeof value === 'string') {
        result[key] = value;
      } else if (Array.isArray(value)) {
        result[key] = value.join(', ');
      } else if (value === null) {
        result[key] = '—';
      }
    }
    return result;
  }

  /** Evidence values that are not used by the translated sentence are shown as details. */
  function evidenceLines(detection: Detection): string[] {
    const lines: string[] = [];
    for (const key of ['path', 'commandLine', 'key', 'value', 'data', 'name', 'address', 'text', 'process', 'target']) {
      const value = detection.evidence?.[key];
      if (typeof value === 'string' && value) lines.push(value);
    }
    return lines;
  }
</script>

{#if sorted.length === 0}
  <p class="text-sm text-muted">{t('security.noDetections')}</p>
{:else}
  <ul class="space-y-2">
    {#each sorted as detection, index (index)}
      <li class={['rounded-lg border px-3 py-2 text-sm', colors[detection.severity]]}>
        <div class="flex items-start gap-2">
          <Icon name={detection.severity === 'info' ? 'info' : 'alert'} size={15} class="mt-0.5 shrink-0" />
          <div class="min-w-0">
            <span class="font-semibold">{t(`severity.${detection.severity}`)}</span>
            <span class="text-fg/90"> — {describe(detection)}</span>
            {#each evidenceLines(detection) as line (line)}
              <div class="mt-1 font-mono text-xs break-all text-muted">{line}</div>
            {/each}
          </div>
        </div>
      </li>
    {/each}
  </ul>
{/if}
