<script lang="ts">
  import Icon from './Icon.svelte';

  interface Props {
    ok: boolean;
    message: string;
    /** Smaller text, for a table cell. */
    compact?: boolean;
    class?: string;
  }

  let { ok, message, compact = false, class: extra = '' }: Props = $props();
</script>

<p
  class={['flex items-center', compact ? 'gap-1 text-xs' : 'gap-2 text-sm', ok ? 'text-success' : 'text-danger', extra]}
>
  <Icon name={ok ? 'check' : 'alert'} size={compact ? 12 : 15} />
  {message}
</p>
