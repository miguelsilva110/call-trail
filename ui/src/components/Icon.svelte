<script lang="ts">
  type Name = 'up' | 'down' | 'check' | 'close' | 'back' | 'message' | 'expand' | 'collapse' | 'plus';
  let { name, size = 14 }: { name: Name; size?: number } = $props();

  const paths: Record<Name, string> = {
    up: 'M12 19V5M5 12l7-7 7 7',
    down: 'M12 5v14M19 12l-7 7-7-7',
    check: 'M5 12.5l4.5 4.5L19 7.5',
    close: 'M6 6l12 12M18 6L6 18',
    back: 'M19 12H5M12 19l-7-7 7-7',
    message: 'M4 5h16v11H9l-5 4z',
    expand: 'M4 9l8 8 8-8',
    collapse: 'M4 15l8-8 8 8',
    plus: 'M12 5v14M5 12h14',
  };
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path d={paths[name]} />
</svg>
