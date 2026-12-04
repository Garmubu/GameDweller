<script lang="ts">
  import type { GameStatus } from '$lib/api';
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    status: GameStatus;
    class?: string;
  }

  let { status, class: className = '' }: Props = $props();

  const styles: Record<GameStatus, string> = {
    wanted: 'bg-subtle/20 text-muted',
    searching: 'bg-info/15 text-info',
    downloading: 'bg-accent/15 text-accent-strong',
    to_analyze: 'bg-warning/15 text-warning',
    tested: 'bg-success/15 text-success',
    installed: 'bg-success/25 text-success',
    error: 'bg-danger/15 text-danger',
  };
</script>

<span
  class={[
    'inline-flex items-center rounded-md px-2 py-0.5 text-[11px] font-semibold tracking-wide whitespace-nowrap uppercase',
    styles[status],
    className,
  ]}
>
  {t(`status.${status}`)}
</span>
