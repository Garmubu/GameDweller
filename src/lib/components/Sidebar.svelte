<script lang="ts">
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { t } from '$lib/i18n/index.svelte';
  import { appState } from '$lib/stores/settings.svelte';

  import Icon, { type IconName } from './Icon.svelte';

  interface Props {
    /** Number of active downloads, shown as a badge. */
    activeDownloads?: number;
  }

  let { activeDownloads = 0 }: Props = $props();

  const items = [
    { path: '/discover', label: 'nav.discover', icon: 'discover' },
    { path: '/library', label: 'nav.library', icon: 'library' },
    { path: '/downloads', label: 'nav.downloads', icon: 'downloads' },
    { path: '/indexers', label: 'nav.indexers', icon: 'indexers' },
    { path: '/activity', label: 'nav.activity', icon: 'activity' },
    { path: '/settings', label: 'nav.settings', icon: 'settings' },
  ] as const satisfies readonly { path: string; label: string; icon: IconName }[];

  function isActive(path: string): boolean {
    const current = page.url.pathname;
    return current === path || current.startsWith(`${path}/`);
  }
</script>

<nav
  class="flex h-full w-56 shrink-0 flex-col border-r border-line bg-panel px-3 py-4"
  aria-label="Navigation"
>
  <div class="mb-6 flex items-center gap-2.5 px-2">
    <img src="/favicon.png" alt="" class="h-8 w-8" />
    <div class="leading-tight">
      <div class="text-[15px] font-semibold tracking-tight">GameDweller</div>
      <div class="text-[11px] text-subtle">v{appState.info?.version ?? '—'}</div>
    </div>
  </div>

  <ul class="flex flex-1 flex-col gap-0.5">
    {#each items as item (item.path)}
      {@const active = isActive(item.path)}
      <li>
        <a
          href={resolve(item.path)}
          class={[
            'flex items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors',
            active
              ? 'bg-accent/15 text-accent-strong'
              : 'text-muted hover:bg-hover hover:text-fg',
          ]}
          aria-current={active ? 'page' : undefined}
        >
          <Icon name={item.icon} size={18} />
          <span class="flex-1">{t(item.label)}</span>
          {#if item.path === '/downloads' && activeDownloads > 0}
            <span
              class="rounded-full bg-accent px-1.5 py-0.5 text-[10px] leading-none font-semibold text-accent-fg"
            >
              {activeDownloads}
            </span>
          {/if}
        </a>
      </li>
    {/each}
  </ul>
</nav>
