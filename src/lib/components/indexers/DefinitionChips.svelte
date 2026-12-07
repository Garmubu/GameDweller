<script lang="ts">
  import type { DefinitionMeta } from '$lib/api';
  import { t } from '$lib/i18n/index.svelte';
  import { typeClass } from '$lib/utils/catalog';

  interface Props {
    definition: Pick<DefinitionMeta, 'type' | 'language' | 'games' | 'custom'>;
    /** The site is already configured. */
    added?: boolean;
  }

  let { definition, added = false }: Props = $props();
</script>

{#if added}<span class="chip border-success/40 text-success">{t('catalog.added')}</span>{/if}
{#if definition.custom}<span class="chip">{t('catalog.custom')}</span>{/if}
{#if definition.games}<span class="chip border-accent/40 text-accent">{t('catalog.games')}</span>{/if}
{#if definition.language}<span class="chip">{definition.language}</span>{/if}
<span class={['chip', typeClass(definition.type)]}>{t(`catalog.types.${definition.type}`)}</span>
