<script lang="ts">
  import Icon from './Icon.svelte';

  interface Props {
    label: string;
    /** Explanation shown on hover. */
    title?: string;
    /** The table is sorted by this column. */
    active: boolean;
    descending: boolean;
    onclick: () => void;
  }

  let { label, title, active, descending, onclick }: Props = $props();
</script>

<!-- Header of a column the table can be sorted by. -->
<button class="inline-flex items-center gap-1 hover:text-fg" {title} {onclick}>
  {label}
  {#if active}
    <Icon name="chevronDown" size={12} class={descending ? '' : 'rotate-180'} />
  {/if}
</button>
