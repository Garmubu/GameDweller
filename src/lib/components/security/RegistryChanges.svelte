<script lang="ts">
  import type { RegistryCategory, RegistryChange, RuleDescription } from '$lib/api';
  import CopyButton from '$lib/components/CopyButton.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { ruleText } from '$lib/utils/rules';

  interface Props {
    entries: RegistryChange[];
    background: number;
    /** Descriptions of the rules, shipped with the report. */
    descriptions: Record<string, RuleDescription>;
  }

  let { entries, background, descriptions }: Props = $props();

  /** Data longer than this is cut, with a button to copy all of it. */
  const MAX_DATA = 200;

  const CATEGORIES: RegistryCategory[] = [
    'autostart',
    'service',
    'security_policy',
    'uninstall',
    'file_association',
    'game_setting',
    'other',
  ];

  const detections = $derived(entries.filter((entry) => entry.detection !== null));
  const groups = $derived(
    CATEGORIES.map((category) => ({
      category,
      entries: entries.filter((entry) => entry.detection === null && entry.category === category),
    })).filter((group) => group.entries.length > 0),
  );
  const backgroundEntries = $derived(entries.filter((entry) => entry.category === 'background'));

  function valueLabel(entry: RegistryChange): string {
    if (entry.value === null) return t('test.registry.keyItself');
    return entry.value === '' ? t('test.registry.defaultValue') : entry.value;
  }
</script>

{#snippet change(entry: RegistryChange)}
  <li class="space-y-0.5 py-1.5">
    <div class="font-mono text-xs break-all">{entry.key}</div>
    <div class="flex flex-wrap items-center gap-2 text-xs">
      <span class="font-mono text-muted">{valueLabel(entry)}</span>
      <span class="chip">{t(`test.registry.kind.${entry.kind}`)}</span>
    </div>
    {#if entry.data}
      <div class="flex items-start gap-2 text-xs">
        <span class="min-w-0 font-mono break-all text-subtle">
          {entry.data.length > MAX_DATA ? `${entry.data.slice(0, MAX_DATA)}…` : entry.data}
        </span>
        {#if entry.data.length > MAX_DATA}<CopyButton text={entry.data} />{/if}
      </div>
    {/if}
  </li>
{/snippet}

<div class="space-y-3">
  {#if detections.length > 0}
    <div>
      <h5 class="text-xs font-semibold text-danger">{t('test.registry.detections')}</h5>
      <ul class="divide-y divide-line">
        {#each detections as entry, index (index)}
          <li class="py-1.5">
            <p class="text-xs font-medium">
              {ruleText(descriptions[entry.detection ?? ''], getLocale()) ?? entry.detection}
            </p>
            <ul>{@render change(entry)}</ul>
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#each groups as group (group.category)}
    <div>
      <h5 class="text-xs font-semibold">{t(`test.registry.category.${group.category}`)}</h5>
      {#if group.category === 'game_setting'}
        <p class="text-xs text-muted">{t('test.registry.gameSettingHelp')}</p>
      {/if}
      <ul class="max-h-64 divide-y divide-line overflow-y-auto">
        {#each group.entries as entry, index (index)}
          {@render change(entry)}
        {/each}
      </ul>
    </div>
  {/each}

  {#if background > 0}
    <details>
      <summary class="cursor-pointer text-xs font-semibold">
        {t('test.registry.background', { count: background })}
      </summary>
      <p class="mt-1 text-xs text-muted">{t('test.registry.backgroundHelp')}</p>
      <ul class="max-h-64 divide-y divide-line overflow-y-auto">
        {#each backgroundEntries as entry, index (index)}
          {@render change(entry)}
        {/each}
      </ul>
    </details>
  {/if}
</div>
