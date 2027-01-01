<script lang="ts">
  /** One compact row of the step trace: icon, title, a muted hint, and meta. */
  import { cn } from '$lib/utils';
  import type { Component } from 'svelte';

  let {
    icon: Icon,
    title,
    description,
    meta,
    status,
  }: {
    icon: Component<{ class?: string }>;
    title: string;
    description?: string | null;
    /** Right-aligned detail, e.g. the run time. */
    meta?: string | null;
    status?: 'running' | 'error';
  } = $props();
</script>

<span class="flex min-w-0 flex-1 items-center gap-2 text-xs">
  <span
    class={cn(
      'flex size-4 shrink-0 items-center justify-center text-muted-foreground',
      status === 'running' && 'text-primary motion-safe:animate-pulse',
      status === 'error' && 'text-destructive',
    )}
  >
    <Icon class="size-3.5" />
  </span>
  <span
    class={cn(
      'shrink-0 font-medium text-foreground',
      status === 'running' && 'motion-safe:animate-pulse',
      status === 'error' && 'text-destructive',
    )}
  >
    {title}
  </span>
  {#if description}
    <span class="min-w-0 truncate text-muted-foreground">{description}</span>
  {/if}
  {#if meta}
    <span class="ml-auto shrink-0 pl-2 text-[10px] text-muted-foreground/70 tabular-nums">
      {meta}
    </span>
  {/if}
</span>
