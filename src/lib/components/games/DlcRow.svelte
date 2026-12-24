<script lang="ts">
  import type { Snippet } from 'svelte';

  import type { DlcInfo } from '$lib/api';
  import { getLocale } from '$lib/i18n/index.svelte';
  import { formatReleaseDate } from '$lib/utils/format';

  /** A DLC in a list: picture, title and release date. */
  interface Props {
    dlc: DlcInfo;
    /** State and actions, at the end of the row. */
    children?: Snippet;
  }

  let { dlc, children }: Props = $props();
</script>

<li class="flex items-center gap-3 px-3 py-2">
  {#if dlc.header}
    <img src={dlc.header} alt="" loading="lazy" class="h-9 w-20 rounded object-cover" />
  {/if}
  <span class="min-w-0 flex-1 truncate text-sm" title={dlc.title}>{dlc.title}</span>
  {#if dlc.releaseDate}
    <span class="text-xs whitespace-nowrap text-subtle">{formatReleaseDate(dlc.releaseDate, getLocale())}</span>
  {/if}
  {@render children?.()}
</li>
