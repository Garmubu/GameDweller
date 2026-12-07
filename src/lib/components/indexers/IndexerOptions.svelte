<script lang="ts">
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    /** Results of the indexer skip the extra checks of untrusted sources. */
    trusted: boolean;
    enabled: boolean;
  }

  let { trusted = $bindable(), enabled = $bindable() }: Props = $props();
</script>

<label class="flex items-start gap-2 text-sm">
  <input type="checkbox" class="mt-0.5" bind:checked={trusted} />
  <span>
    {t('indexers.fields.trusted')}
    <span class="block text-xs text-subtle">{t('indexers.fields.trustedHelp')}</span>
  </span>
</label>
<label class="flex items-center gap-2 text-sm">
  <input type="checkbox" bind:checked={enabled} />
  {t('indexers.fields.enabled')}
</label>
