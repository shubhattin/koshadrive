<script lang="ts">
  import { Collapsible } from '$lib/components/ui/collapsible/index.js';
  import { cn } from '$lib/utils';
  import type { Snippet } from 'svelte';

  // indexing

  interface ToolProps {
    class?: string;
    children?: Snippet;
    [key: string]: any;
  }

  let { class: className = '', children, ...restProps }: ToolProps = $props();
</script>

<Collapsible class={cn('group not-prose mb-4 w-full rounded-md border', className)} {...restProps}>
  {@render children?.()}
</Collapsible>
