<script lang="ts">
  import Icon from './Icon.svelte';

  interface Props {
    ok: boolean;
    message: string;
  }

  let { ok, message }: Props = $props();
</script>

<p class={['flex items-center gap-2 text-sm', ok ? 'text-success' : 'text-danger']}>
  <Icon name={ok ? 'check' : 'alert'} size={15} />
  {message}
</p>
