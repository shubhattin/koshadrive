<script lang="ts">
  /** "3 of 12" with previous/next, for stepping through highlighted matches. */
  import { Button } from '$lib/components/ui/button';
  import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
  import ChevronUpIcon from '@lucide/svelte/icons/chevron-up';

  let {
    current,
    total,
    label = 'match',
    onPrev,
    onNext,
  }: {
    /** 1-based; 0 when nothing is selected. */
    current: number;
    total: number;
    label?: string;
    onPrev: () => void;
    onNext: () => void;
  } = $props();
</script>

<span class="flex items-center gap-0.5 text-xs tabular-nums">
  <span class="px-1 text-muted-foreground" role="status" aria-live="polite">
    {#if total === 0}
      No {label}es
    {:else}
      {current || '–'} of {total}
    {/if}
  </span>
  <Button
    variant="ghost"
    size="icon"
    class="size-7"
    aria-label={`Previous ${label}`}
    title={`Previous ${label}`}
    disabled={total === 0}
    onclick={onPrev}
  >
    <ChevronUpIcon class="size-4" aria-hidden="true" />
  </Button>
  <Button
    variant="ghost"
    size="icon"
    class="size-7"
    aria-label={`Next ${label}`}
    title={`Next ${label}`}
    disabled={total === 0}
    onclick={onNext}
  >
    <ChevronDownIcon class="size-4" aria-hidden="true" />
  </Button>
</span>
