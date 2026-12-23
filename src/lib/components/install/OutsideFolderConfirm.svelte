<script lang="ts">
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    /** Folder of the game, outside the games folder. */
    path: string;
    /** The user agreed to delete it. */
    confirmed: boolean;
    disabled?: boolean;
  }

  let { path, confirmed = $bindable(), disabled = false }: Props = $props();
</script>

<div class="space-y-2 rounded-lg bg-warning/10 px-3 py-2 text-warning">
  <p>{t('uninstall.outside')}</p>
  <label class="flex items-start gap-2">
    <input type="checkbox" class="mt-0.5" bind:checked={confirmed} {disabled} />
    <span class="break-all">{t('uninstall.confirmOutside', { path })}</span>
  </label>
</div>
