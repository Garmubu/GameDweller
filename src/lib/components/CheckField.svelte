<script lang="ts">
  interface Props {
    checked: boolean;
    label: string;
    hint?: string;
    onchange?: () => void;
  }

  let { checked = $bindable(), label, hint, onchange }: Props = $props();
</script>

<label class="flex items-start gap-3">
  <input type="checkbox" class="mt-0.5" bind:checked {onchange} />
  <span class="min-w-0">
    <span class="block text-sm font-semibold">{label}</span>
    {#if hint}<span class="mt-1 block text-xs text-muted">{hint}</span>{/if}
  </span>
</label>
