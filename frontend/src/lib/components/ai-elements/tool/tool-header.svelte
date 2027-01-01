<script lang="ts">
  import { CollapsibleTrigger } from '$lib/components/ui/collapsible/index.js';
  import { cn } from '$lib/utils';
  import CheckCircleIcon from '@lucide/svelte/icons/check-circle';
  import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
  import CircleIcon from '@lucide/svelte/icons/circle';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import XCircleIcon from '@lucide/svelte/icons/x-circle';

  type ToolUIPartType = string;
  type ToolUIPartState =
    | 'input-streaming'
    | 'input-available'
    | 'output-available'
    | 'output-error';

  interface ToolHeaderProps {
    type: ToolUIPartType;
    state: ToolUIPartState;
    /** One-line hint shown beside the label while the row is collapsed. */
    detail?: string;
    class?: string;
    [key: string]: any;
  }

  let { type, state, detail = '', class: className = '', ...restProps }: ToolHeaderProps = $props();

  let status = $derived.by(() => {
    const labels = {
      'input-streaming': 'Pending',
      'input-available': 'Running',
      'output-available': 'Done',
      'output-error': 'Error',
    } as const;
    const icons = {
      'input-streaming': CircleIcon,
      'input-available': LoaderCircleIcon,
      'output-available': CheckCircleIcon,
      'output-error': XCircleIcon,
    } as const;
    return { Icon: icons[state], label: labels[state] };
  });

  let StatusIcon = $derived(status.Icon);
  let id = $props.id();
</script>

<CollapsibleTrigger
  {id}
  class={cn(
    'flex w-full min-w-0 items-center gap-2 px-3 py-2.5 text-left hover:bg-muted/40',
    className,
  )}
  {...restProps}
>
  <span class="shrink-0 text-sm leading-none font-medium">{type}</span>
  {#if detail}
    <span class="text-muted-foreground/50" aria-hidden="true">·</span>
    <span class="min-w-0 flex-1 truncate text-sm leading-none text-muted-foreground">{detail}</span>
  {:else}
    <span class="flex-1"></span>
  {/if}
  <span
    class={cn(
      'ml-auto inline-flex shrink-0 items-center gap-1.5 text-xs leading-none',
      state === 'output-error' ? 'text-destructive' : 'text-muted-foreground',
    )}
  >
    <StatusIcon
      class={cn(
        'size-3.5',
        (state === 'input-available' || state === 'input-streaming') &&
          'animate-spin motion-reduce:animate-none',
        state === 'output-available' && 'text-emerald-600 dark:text-emerald-400',
      )}
    />
    {status.label}
  </span>
  <ChevronDownIcon
    class="size-4 shrink-0 text-muted-foreground/70 transition-transform group-data-[state=open]:rotate-180"
  />
</CollapsibleTrigger>
