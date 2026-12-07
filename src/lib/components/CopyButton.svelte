<script lang="ts">
  import { t } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';

  interface Props {
    /** Text put in the clipboard. */
    text: string;
  }

  let { text }: Props = $props();

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      notify('success', t('common.copied'));
    } catch (err) {
      notifyError(err);
    }
  }
</script>

<button type="button" class="btn btn-ghost btn-sm" onclick={copy}>{t('common.copy')}</button>
