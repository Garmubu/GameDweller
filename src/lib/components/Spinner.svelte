<script lang="ts">
  interface Props {
    size?: number;
    class?: string;
  }

  let { size = 18, class: className = '' }: Props = $props();
</script>

<svg
  class={['animate-spin text-accent', className]}
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  role="status"
  aria-label="…"
>
  <circle cx="12" cy="12" r="9" stroke="currentColor" stroke-opacity="0.2" stroke-width="3" />
  <path d="M21 12a9 9 0 00-9-9" stroke="currentColor" stroke-width="3" stroke-linecap="round" />
</svg>
