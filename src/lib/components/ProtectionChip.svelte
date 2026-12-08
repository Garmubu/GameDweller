<script lang="ts">
  import type { Protection } from '$lib/api';
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    protection: Protection;
  }

  let { protection }: Props = $props();
</script>

<span class="chip border-warning/40 text-warning" title={t('protection.help')}>
  {t(`protection.${protection}`)}
</span>
