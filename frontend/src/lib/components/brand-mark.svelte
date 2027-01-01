<script lang="ts">
  /** Koshadrive mark: a page with a keyhole (kosha = treasury). */
  let { class: className = 'size-7' }: { class?: string } = $props();
</script>

<svg viewBox="0 0 64 64" class={className} aria-hidden="true">
  <rect width="64" height="64" rx="15" fill="#5a3a9e" />
  <path d="M17 15a5 5 0 0 1 5-5h14l12 12v27a5 5 0 0 1-5 5H22a5 5 0 0 1-5-5Z" fill="#fff" />
  <path d="m36 10 12 12h-9a3 3 0 0 1-3-3Z" fill="#c9b6f2" />
  <circle cx="32.5" cy="33" r="5" fill="#5a3a9e" />
  <path d="M30.5 35h4l2 10h-8Z" fill="#5a3a9e" />
</svg>
