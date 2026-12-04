<script lang="ts">
  import { page } from '$app/state';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import { t } from '$lib/i18n/index.svelte';
</script>

<div class="mx-auto max-w-6xl px-8 py-7">
  <EmptyState icon="gamepad" title={`#${page.params.id}`} description={t('common.comingSoon')} />
</div>
