<script lang="ts">
  import type { InstallFlags } from '$lib/api';
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    install: InstallFlags | null;
    /** Only the most important badge (library grid). */
    compact?: boolean;
    class?: string;
  }

  let { install, compact = false, class: className = '' }: Props = $props();

  const badges = $derived.by(() => {
    if (!install) return [];
    const list: { key: string; style: string }[] = [];
    if (install.missing) list.push({ key: 'missing', style: 'bg-danger/15 text-danger' });
    if (install.needsExecutable) list.push({ key: 'needsExecutable', style: 'bg-warning/15 text-warning' });
    if (install.updateAvailable) list.push({ key: 'update', style: 'bg-accent/15 text-accent-strong' });
    if (install.foundByScan) {
      list.push({ key: 'foundByScan', style: 'bg-info/15 text-info' });
      list.push({ key: 'untested', style: 'bg-warning/15 text-warning' });
    }
    return compact ? list.slice(0, 1) : list;
  });
</script>

{#each badges as badge (badge.key)}
  <span
    class={[
      'inline-flex items-center rounded-md px-2 py-0.5 text-[11px] font-semibold whitespace-nowrap',
      badge.style,
      className,
    ]}
  >
    {t(`games.badges.${badge.key}`)}
  </span>
{/each}
