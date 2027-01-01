<script lang="ts">
  /** A step row that expands to its details. Collapsed by default. */
  import * as Collapsible from '$lib/components/ui/collapsible';
  import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
  import type { Snippet } from 'svelte';

  let {
    open = $bindable(false),
    line,
    children,
  }: { open?: boolean; line: Snippet; children: Snippet } = $props();
</script>

<Collapsible.Root bind:open>
  <Collapsible.Trigger
    class="group/step flex w-full min-w-0 cursor-pointer items-center gap-1 rounded-md px-1 py-1 text-left transition-colors hover:bg-muted/60 focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none"
  >
    {@render line()}
    <ChevronRightIcon
      class="size-3.5 shrink-0 text-muted-foreground transition-transform duration-200 group-data-[state=open]/step:rotate-90"
      aria-hidden="true"
    />
  </Collapsible.Trigger>
  <Collapsible.Content class="mt-1 mb-2 ml-7 flex min-w-0 flex-col gap-2">
    {@render children()}
  </Collapsible.Content>
</Collapsible.Root>
