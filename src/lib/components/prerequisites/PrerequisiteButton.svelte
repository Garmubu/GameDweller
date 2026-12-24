<script lang="ts">
  import type { Prerequisite } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { installPrerequisite, prerequisiteProgress } from '$lib/stores/prerequisites.svelte';

  interface Props {
    prerequisite: Prerequisite;
    oninstalled?: () => void;
  }

  let { prerequisite, oninstalled }: Props = $props();

  const progress = $derived(prerequisiteProgress());
  /** This component is being installed, not another one. */
  const installing = $derived(progress?.prerequisite === prerequisite ? progress : null);

  async function install() {
    if (await installPrerequisite(prerequisite)) oninstalled?.();
  }
</script>

<button class="btn btn-sm shrink-0" onclick={install} disabled={progress !== null}>
  {#if installing}<Spinner size={13} />{:else}<Icon name="downloads" size={14} />{/if}
  {#if installing?.phase === 'downloading'}
    {t('prerequisites.downloading', { percent: installing.percent ?? 0 })}
  {:else if installing}
    {t('prerequisites.installing')}
  {:else}
    {t('prerequisites.install')}
  {/if}
</button>
