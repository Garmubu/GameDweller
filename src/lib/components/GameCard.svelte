<script lang="ts">
  import type { Snippet } from 'svelte';

  import type { CardLayout } from '$lib/api';
  import { t } from '$lib/i18n/index.svelte';
  import { cardAspect } from '$lib/utils/cards';

  import Cover from './Cover.svelte';
  import Icon from './Icon.svelte';
  import Spinner from './Spinner.svelte';

  interface Props {
    title: string;
    cover: string | null;
    coverFallback: string | null;
    /** Wide image of the landscape layout; the cover is shown on a blurred copy of itself
     * when it is missing. */
    landscape?: string | null;
    layout?: CardLayout;
    /** Identifier of the game in the library, if any. */
    libraryId?: number | null;
    subtitle?: string | null;
    adding?: boolean;
    onopen: () => void;
    /** Shows an "Add to library" button when provided. */
    onadd?: () => void;
    badge?: Snippet;
  }

  let {
    title,
    cover,
    coverFallback,
    landscape = null,
    layout = 'portrait',
    libraryId = null,
    subtitle = null,
    adding = false,
    onopen,
    onadd,
    badge,
  }: Props = $props();

  const sources = $derived(layout === 'landscape' ? [landscape, cover, coverFallback] : [cover, coverFallback]);
</script>

<div class="group relative flex flex-col">
  <button
    class={[
      'relative block w-full overflow-hidden rounded-xl border border-line bg-elevated text-left shadow-sm transition duration-200 group-hover:-translate-y-0.5 group-hover:border-accent/60 group-hover:shadow-panel',
      cardAspect(layout),
    ]}
    onclick={onopen}
    aria-label={title}
    data-layout={layout}
  >
    <Cover {sources} alt={title} class="h-full w-full" />
    {#if badge}
      <span class="absolute top-2 right-2">{@render badge()}</span>
    {/if}
  </button>

  {#if onadd || libraryId}
    <div class="absolute right-2 bottom-[3.25rem] left-2 flex justify-center">
      {#if libraryId}
        <span
          class="inline-flex items-center gap-1 rounded-lg bg-black/70 px-2 py-1 text-[11px] font-semibold text-white backdrop-blur"
        >
          <Icon name="check" size={13} />
          {t('discover.inLibrary')}
        </span>
      {:else if onadd}
        <button
          class="btn btn-primary btn-sm w-full opacity-0 shadow-panel transition-opacity group-focus-within:opacity-100 group-hover:opacity-100"
          onclick={onadd}
          disabled={adding}
        >
          {#if adding}<Spinner size={13} class="text-accent-fg" />{:else}<Icon
              name="plus"
              size={14}
            />{/if}
          {t('discover.add')}
        </button>
      {/if}
    </div>
  {/if}

  <div class="mt-2 min-h-[2.75rem] px-0.5">
    <div class="line-clamp-2 text-[13px] leading-snug font-medium" {title}>{title}</div>
    {#if subtitle}
      <div class="mt-0.5 truncate text-xs text-subtle">{subtitle}</div>
    {/if}
  </div>
</div>
