<script lang="ts">
  import { cn } from '$lib/utils.js';
  import { Drawer as DrawerPrimitive } from 'vaul-svelte';

  let {
    ref = $bindable(null),
    class: className,
    ...restProps
  }: DrawerPrimitive.OverlayProps = $props();
</script>

<DrawerPrimitive.Overlay
  bind:ref
  data-slot="drawer-overlay"
  class={cn('fixed inset-0 z-50 bg-black/30 supports-backdrop-filter:backdrop-blur-sm', className)}
  {...restProps}
/>
