<script lang="ts">
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    /** Identifier of the form submitted by "Save". */
    form: string;
    testing: boolean;
    saving: boolean;
    /** "Test" is available (the form holds enough to test). */
    canTest: boolean;
    /** "Save" is available. */
    canSave?: boolean;
    ontest: () => void;
    oncancel: () => void;
  }

  let { form, testing, saving, canTest, canSave = true, ontest, oncancel }: Props = $props();
</script>

<button class="btn mr-auto" onclick={ontest} disabled={testing || !canTest}>
  {#if testing}<Spinner size={14} />{:else}<Icon name="flask" size={15} />{/if}
  {t('common.test')}
</button>
<button class="btn" onclick={oncancel}>{t('common.cancel')}</button>
<button class="btn btn-primary" type="submit" {form} disabled={saving || !canSave}>
  {#if saving}<Spinner size={14} class="text-accent-fg" />{/if}
  {t('common.save')}
</button>
