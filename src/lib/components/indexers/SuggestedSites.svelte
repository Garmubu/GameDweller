<script lang="ts">
  import type { DefinitionMeta } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { typeClass } from '$lib/utils/catalog';

  interface Props {
    definitions: DefinitionMeta[];
    /** Definitions already configured: shown as added. */
    added?: string[];
    /** One small button per site (catalog window), instead of cards (assistant). */
    compact?: boolean;
    onpick: (id: string) => void;
  }

  let { definitions, added = [], compact = false, onpick }: Props = $props();
</script>

{#if compact}
  <div class="flex flex-wrap gap-2">
    {#each definitions as definition (definition.id)}
      {@const isAdded = added.includes(definition.id)}
      <button
        type="button"
        class={['btn btn-sm', isAdded && 'border-success/40 text-success']}
        disabled={isAdded}
        title={definition.description}
        onclick={() => onpick(definition.id)}
      >
        <Icon name={isAdded ? 'check' : 'star'} size={13} />
        {definition.name}
      </button>
    {/each}
  </div>
{:else}
  <div class="grid gap-2 sm:grid-cols-2">
    {#each definitions as definition (definition.id)}
      {@const isAdded = added.includes(definition.id)}
      <button
        type="button"
        class={[
          'flex items-start gap-3 rounded-lg border px-3 py-2.5 text-left transition-colors',
          isAdded ? 'cursor-default border-success/40 bg-success/5' : 'border-line hover:border-accent/50 hover:bg-hover',
        ]}
        disabled={isAdded}
        onclick={() => onpick(definition.id)}
      >
        <div class="min-w-0 flex-1">
          <div class="truncate text-sm font-medium">{definition.name}</div>
          {#if definition.description}
            <div class="line-clamp-2 text-xs text-muted">{definition.description}</div>
          {/if}
          <div class="mt-1.5 flex flex-wrap gap-1">
            {#if definition.language}<span class="chip">{definition.language}</span>{/if}
            <span class={['chip', typeClass(definition.type)]}>{t(`catalog.types.${definition.type}`)}</span>
          </div>
        </div>
        {#if isAdded}
          <span class="flex shrink-0 items-center gap-1 text-xs font-medium text-success">
            <Icon name="check" size={13} />
            {t('catalog.added')}
          </span>
        {:else}
          <span class="flex shrink-0 items-center gap-1 text-xs font-medium text-accent">
            <Icon name="plus" size={13} />
            {t('catalog.add')}
          </span>
        {/if}
      </button>
    {/each}
  </div>
{/if}
