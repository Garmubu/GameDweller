<script lang="ts">
  import type { DefinitionMeta } from '$lib/api';
  import { t } from '$lib/i18n/index.svelte';
  import { typeClass } from '$lib/utils/catalog';

  interface Props {
    definition: Pick<DefinitionMeta, 'type' | 'language' | 'games' | 'custom'>;
    /** The site is already configured. */
    added?: boolean;
    /** Tells the sites that list games. */
    games?: boolean;
  }

  let { definition, added = false, games = true }: Props = $props();
</script>

{#if added}<span class="tag tag-success">{t('catalog.added')}</span>{/if}
{#if definition.custom}<span class="tag">{t('catalog.custom')}</span>{/if}
{#if games && definition.games}<span class="tag">{t('catalog.games')}</span>{/if}
{#if definition.language}<span class="tag">{definition.language}</span>{/if}
<span class={['tag', typeClass(definition.type)]}>{t(`catalog.types.${definition.type}`)}</span>
