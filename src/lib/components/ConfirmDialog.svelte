<script lang="ts">
  import { t } from '$lib/i18n/index.svelte';

  import Modal from './Modal.svelte';
  import Spinner from './Spinner.svelte';

  interface Props {
    open: boolean;
    title: string;
    message: string;
    confirmLabel: string;
    danger?: boolean;
    busy?: boolean;
    onconfirm: () => void;
    oncancel: () => void;
  }

  let {
    open,
    title,
    message,
    confirmLabel,
    danger = false,
    busy = false,
    onconfirm,
    oncancel,
  }: Props = $props();
</script>

<Modal {open} {title} onclose={oncancel} size="max-w-md">
  <p class="px-5 py-4 text-sm whitespace-pre-line text-muted">{message}</p>
  {#snippet footer()}
    <button class="btn" onclick={oncancel} disabled={busy}>{t('common.cancel')}</button>
    <button class={['btn', danger ? 'btn-danger' : 'btn-primary']} onclick={onconfirm} disabled={busy}>
      {#if busy}<Spinner size={14} class="text-white" />{/if}
      {confirmLabel}
    </button>
  {/snippet}
</Modal>
