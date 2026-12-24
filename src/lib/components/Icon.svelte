<script lang="ts" module>
  /** Path helpers: every icon is a list of SVG path data on a 24×24 grid. */
  const circle = (cx: number, cy: number, r: number) =>
    `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;
  const ellipse = (cx: number, cy: number, rx: number, ry: number) =>
    `M${cx - rx} ${cy}a${rx} ${ry} 0 1 0 ${2 * rx} 0a${rx} ${ry} 0 1 0 ${-2 * rx} 0`;
  const rect = (x: number, y: number, w: number, h: number, r = 0) =>
    r === 0
      ? `M${x} ${y}h${w}v${h}h${-w}z`
      : `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${-(w - 2 * r)}a${r} ${r} 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a${r} ${r} 0 0 1 ${r} ${-r}z`;
  const dot = (x: number, y: number) => `M${x} ${y}h.01`;

  const ICONS = {
    discover: [circle(12, 12, 9), 'M15.5 8.5l-2 5-5 2 2-5z'],
    library: [rect(3, 4, 5, 16, 1), rect(10, 4, 5, 16, 1), 'M17.2 5.3l2.9-.8 3 14.6-2.9.8z'],
    downloads: ['M12 3v12', 'M7 10l5 5 5-5', 'M5 20h14'],
    indexers: [
      ellipse(12, 6, 8, 3),
      'M4 6v6c0 1.7 3.6 3 8 3s8-1.3 8-3V6',
      'M4 12v6c0 1.7 3.6 3 8 3s8-1.3 8-3v-6',
    ],
    activity: ['M3 12h4l3-8 4 16 3-8h4'],
    settings: [
      'M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1',
      circle(15, 6, 2),
      circle(9, 12, 2),
      circle(17, 18, 2),
    ],
    search: [circle(11, 11, 7), 'M20 20l-4-4'],
    plus: ['M12 5v14M5 12h14'],
    globe: [circle(12, 12, 9), ellipse(12, 12, 4, 9), 'M3 12h18'],
    close: ['M6 6l12 12M18 6L6 18'],
    check: ['M5 12.5l4.5 4.5L19 7.5'],
    alert: ['M12 4l9 16H3z', 'M12 10v4', dot(12, 17.5)],
    info: [circle(12, 12, 9), 'M12 11v6', dot(12, 7.5)],
    shield: ['M12 3l8 3v6c0 4.5-3.4 8-8 9-4.6-1-8-4.5-8-9V6z'],
    shieldCheck: ['M12 3l8 3v6c0 4.5-3.4 8-8 9-4.6-1-8-4.5-8-9V6z', 'M8.5 12l2.5 2.5 4.5-5'],
    play: ['M7 4.5v15l12-7.5z'],
    folder: [
      'M3 6.5A1.5 1.5 0 014.5 5H9l2 2.5h8.5A1.5 1.5 0 0121 9v9.5a1.5 1.5 0 01-1.5 1.5h-15A1.5 1.5 0 013 18.5z',
    ],
    refresh: [
      'M20 11a8 8 0 00-14.5-4.5L4 8',
      'M4 4v4h4',
      'M4 13a8 8 0 0014.5 4.5L20 16',
      'M20 20v-4h-4',
    ],
    trash: ['M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13'],
    edit: ['M4 20h4L19 9l-4-4L4 16z', 'M13 7l4 4'],
    undo: ['M4 9h10a6 6 0 010 12H8', 'M8 5L4 9l4 4'],
    more: [dot(5, 12), dot(12, 12), dot(19, 12)],
    external: ['M14 4h6v6M20 4l-9 9', 'M18 14v5a1 1 0 01-1 1H5a1 1 0 01-1-1V7a1 1 0 011-1h5'],
    chevronLeft: ['M15 5l-7 7 7 7'],
    chevronRight: ['M9 5l7 7-7 7'],
    chevronDown: ['M5 9l7 7 7-7'],
    grid: [rect(4, 4, 7, 7, 1), rect(13, 4, 7, 7, 1), rect(4, 13, 7, 7, 1), rect(13, 13, 7, 7, 1)],
    landscape: [rect(3, 7, 18, 10, 1.5)],
    portrait: [rect(7, 3, 10, 18, 1.5)],
    list: ['M9 6h11M9 12h11M9 18h11', dot(4.5, 6), dot(4.5, 12), dot(4.5, 18)],
    clock: [circle(12, 12, 9), 'M12 7v5l3 2'],
    cpu: [rect(6, 6, 12, 12, 2), 'M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4'],
    flask: [
      'M9 3h6M10 3v6L4.5 18.5A1.7 1.7 0 006 21h12a1.7 1.7 0 001.5-2.5L14 9V3',
      'M7.5 15h9',
    ],
    package: ['M12 3l8 4.5v9L12 21l-8-4.5v-9z', 'M4 7.5l8 4.5 8-4.5M12 12v9'],
    star: ['M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8L3.5 9.7l5.9-.8z'],
    key: [circle(8, 15, 4), 'M11 12l9-9M16 7l3 3M14 9l2 2'],
    link: [
      'M10 14a4 4 0 005.7 0l3-3a4 4 0 00-5.7-5.7l-1 1',
      'M14 10a4 4 0 00-5.7 0l-3 3a4 4 0 005.7 5.7l1-1',
    ],
    pause: ['M8 5v14M16 5v14'],
    stop: [rect(6, 6, 12, 12, 1.5)],
    sort: ['M7 4v16M3.5 16.5L7 20l3.5-3.5M17 20V4M13.5 7.5L17 4l3.5 3.5'],
    gamepad: [
      'M7 8h10a4 4 0 014 4.5l-.6 4A2.5 2.5 0 0116 18l-2-2h-4l-2 2a2.5 2.5 0 01-4.4-1.5l-.6-4A4 4 0 017 8z',
      'M8 11v3M6.5 12.5h3',
      dot(15.5, 12),
      dot(17.5, 13.5),
    ],
    terminal: [rect(3, 4, 18, 16, 2), 'M7 9l3 3-3 3M12 15h5'],
    upload: ['M12 21V9', 'M7 14l5-5 5 5', 'M5 4h14'],
  } satisfies Record<string, string[]>;

  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  interface Props {
    name: IconName;
    size?: number;
    class?: string;
    strokeWidth?: number;
  }

  let { name, size = 18, class: className = '', strokeWidth = 1.8 }: Props = $props();
</script>

<svg
  xmlns="http://www.w3.org/2000/svg"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width={strokeWidth}
  stroke-linecap="round"
  stroke-linejoin="round"
  class={className}
  aria-hidden="true"
>
  {#each ICONS[name] as d, index (index)}
    <path {d} />
  {/each}
</svg>
