<script lang="ts">
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { testSentence } from '$lib/utils/catalog';

  import type { IndexerFormState } from './formState.svelte';

  interface Props {
    /** Identifier of the form submitted by "Save". */
    form: string;
    /** Kind of the indexer (`torznab` or `cardigann`). */
    kind: string;
    status: IndexerFormState;
    /** The form holds enough to be tested and saved. */
    ready: boolean;
    ontest: () => void;
  }

  let { form, kind, status, ready, ontest }: Props = $props();
</script>

<div class="flex min-w-0 flex-1 items-center text-sm" role="status">
  {#if status.testing}
    <Spinner size={16} />
  {:else if status.error}
    <span class="text-danger">{status.error}</span>
  {:else if status.result}
    <span class={status.result.ok ? 'text-success' : 'text-danger'}>
      {status.result.ok ? '✓ ' : ''}{testSentence(kind, status.result)}
    </span>
  {/if}
</div>
<button class="btn" type="button" onclick={ontest} disabled={status.testing || !ready}>{t('common.test')}</button>
<button class="btn btn-primary" type="submit" {form} disabled={status.saving || !ready}>
  {#if status.saving}<Spinner size={14} class="text-accent-fg" />{/if}
  {t('common.save')}
</button>
