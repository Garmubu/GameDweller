<script lang="ts">
  import Icon from '$lib/components/Icon.svelte';
  import IndexerList from '$lib/components/indexers/IndexerList.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import { t } from '$lib/i18n/index.svelte';

  let list = $state<ReturnType<typeof IndexerList> | null>(null);
</script>

<div class="mx-auto max-w-6xl px-8 py-7">
  <PageHeader title={t('indexers.title')}>
    {#snippet actions()}
      <button class="btn btn-primary" onclick={() => list?.add()}>
        <Icon name="plus" size={16} />
        {t('indexers.add')}
      </button>
    {/snippet}
  </PageHeader>

  <IndexerList bind:this={list} />
</div>
