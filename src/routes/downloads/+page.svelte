<script lang="ts">
  import EmptyState from '$lib/components/EmptyState.svelte';
  import PageHeader from '$lib/components/PageHeader.svelte';
  import { t } from '$lib/i18n/index.svelte';
</script>

<div class="mx-auto max-w-6xl px-8 py-7">
  <PageHeader title={t('nav.downloads')} />
  <EmptyState icon="downloads" title={t('nav.downloads')} description={t('common.comingSoon')} />
</div>
