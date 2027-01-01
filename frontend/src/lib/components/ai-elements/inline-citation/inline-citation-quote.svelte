<script lang="ts">
  import { cn } from '$lib/utils';
  import type { Snippet } from 'svelte';
  import type { HTMLAttributes } from 'svelte/elements';

  type Props = HTMLAttributes<HTMLQuoteElement> & {
    children: Snippet;
    class?: string;
  };

  let { children, class: className, ...restProps }: Props = $props();
</script>

<blockquote
  class={cn('border-l-2 border-muted pl-3 text-sm text-muted-foreground italic', className)}
  {...restProps}
>
  {@render children()}
</blockquote>
